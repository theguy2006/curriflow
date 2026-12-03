use crate::{AppState, autenticar};

use axum::{
    Json,
    extract::State,
    http::{HeaderMap, StatusCode},
};

use serde::Serialize;
use serde_json::{Value, json};

use std::env;
use std::time::Duration;

use uuid::Uuid;

// CONFIGURAÇÕES

const MP_API: &str = "https://api.mercadopago.com";

const VALOR_PRO: f64 = 14.90;

type ApiError = (StatusCode, String);

// RESPOSTAS

#[derive(Serialize)]
pub struct AssinaturaResponse {
    id: i32,
    status: String,
    checkout_url: Option<String>,
}

#[derive(Serialize)]
pub struct StatusAssinaturaResponse {
    plano: String,
    assinatura: Option<AssinaturaResponse>,
}

// ERRO INTERNO

fn erro_banco(_: sqlx::Error) -> ApiError {
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Erro ao consultar assinaturas".to_string(),
    )
}

// VALIDAR ENDEREÇO DO CHECKOUT

fn checkout_valido(endereco: &str) -> bool {
    match reqwest::Url::parse(endereco) {
        Ok(url) => {
            url.scheme() == "https"
                && url.username().is_empty()
                && url.password().is_none()
                && matches!(
                    url.host_str(),
                    Some("www.mercadopago.com.br")
                        | Some("mercadopago.com.br")
                        | Some("www.mercadopago.com")
                        | Some("mercadopago.com")
                )
        }

        Err(_) => false,
    }
}

// CRIAR ASSINATURA

pub async fn criar_assinatura(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<AssinaturaResponse>, ApiError> {
    // IDENTIFICAR USUÁRIO

    let usuario_id = autenticar(&state, &headers).await?;

    // CREDENCIAIS

    let access_token = env::var("MP_ACCESS_TOKEN").map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Mercado Pago nao configurado".to_string(),
        )
    })?;

    let back_url = env::var("MP_BACK_URL").map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "URL de retorno nao configurada".to_string(),
        )
    })?;

    // CONSULTAR CONTA

    let plano = sqlx::query_scalar::<_, String>(
        "SELECT plano
         FROM usuarios
         WHERE id = $1",
    )
    .bind(usuario_id)
    .fetch_one(&state.db)
    .await
    .map_err(erro_banco)?;

    if plano == "pro" {
        return Err((
            StatusCode::CONFLICT,
            "Voce ja possui o plano Pro".to_string(),
        ));
    }

    // COMPRADOR DE TESTE

    let payer_email = env::var("MP_TEST_PAYER_EMAIL").map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Email do comprador de teste nao configurado".to_string(),
        )
    })?;

    let payer_email = payer_email.trim().to_string();

    if payer_email.is_empty() || !payer_email.contains('@') {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Email do comprador de teste invalido".to_string(),
        ));
    }

    println!("Mercado Pago: utilizando comprador de teste");

    // VERIFICAR ASSINATURA EXISTENTE

    let existente = sqlx::query_as::<_, (i32, String, Option<String>)>(
        "SELECT id, status, checkout_url
             FROM assinaturas
             WHERE usuario_id = $1
             AND status IN (
                 'pending',
                 'authorized',
                 'paused'
             )
             ORDER BY id DESC
             LIMIT 1",
    )
    .bind(usuario_id)
    .fetch_optional(&state.db)
    .await
    .map_err(erro_banco)?;

    if let Some((id, status, checkout_url)) = existente {
        if status == "pending" {
            if let Some(url) = checkout_url {
                if checkout_valido(&url) {
                    return Ok(Json(AssinaturaResponse {
                        id,
                        status,
                        checkout_url: Some(url),
                    }));
                }
            }
        }

        return Err((
            StatusCode::CONFLICT,
            "Ja existe uma assinatura em processamento.".to_string(),
        ));
    }

    // GERAR REFERÊNCIA EXTERNA

    let referencia = format!("CF-{}-{}", usuario_id, Uuid::new_v4());

    // RESERVAR ASSINATURA NO BANCO

    let assinatura_id = sqlx::query_scalar::<_, i32>(
        "INSERT INTO assinaturas (
                usuario_id,
                referencia_externa,
                status
             )
             VALUES ($1, $2, 'pending')
             ON CONFLICT DO NOTHING
             RETURNING id",
    )
    .bind(usuario_id)
    .bind(&referencia)
    .fetch_optional(&state.db)
    .await
    .map_err(erro_banco)?
    .ok_or((
        StatusCode::CONFLICT,
        "Ja existe uma assinatura em processamento.".to_string(),
    ))?;

    // CONFIGURAR ASSINATURA MENSAL

    let body = json!({

        "reason": "CurriculoFlow Pro",

        "external_reference": referencia,

        "payer_email": payer_email,

        "auto_recurring": {
            "frequency": 1,
            "frequency_type": "months",
            "transaction_amount": VALOR_PRO,
            "currency_id": "BRL"
        },

        "back_url": back_url,

        "status": "pending"

    });

    // ENVIAR AO MERCADO PAGO

    let resposta = state
        .client
        .post(format!("{}/preapproval", MP_API))
        .bearer_auth(&access_token)
        .timeout(Duration::from_secs(30))
        .json(&body)
        .send()
        .await
        .map_err(|erro| {
            eprintln!("Falha de comunicacao com Mercado Pago: {}", erro);

            (
                StatusCode::BAD_GATEWAY,
                "Nao foi possivel confirmar a criacao da assinatura.".to_string(),
            )
        })?;

    let status_http = resposta.status();

    let resultado: Value = resposta.json().await.map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "Resposta invalida do Mercado Pago".to_string(),
        )
    })?;

    // VERIFICAR ERROS

    if !status_http.is_success() {
        eprintln!("Mercado Pago: HTTP {}", status_http);

        eprintln!(
            "Mensagem: {}",
            resultado["message"].as_str().unwrap_or("Erro desconhecido")
        );

        // LIBERAR RESERVA EM CASO DE REJEIÇÃO

        if matches!(status_http.as_u16(), 400 | 401 | 403 | 422) {
            sqlx::query(
                "UPDATE assinaturas
                 SET status = 'failed',
                     atualizado_em = NOW()
                 WHERE id = $1
                 AND mp_assinatura_id IS NULL",
            )
            .bind(assinatura_id)
            .execute(&state.db)
            .await
            .map_err(erro_banco)?;
        }

        return Err((
            StatusCode::BAD_GATEWAY,
            format!("Mercado Pago retornou HTTP {}", status_http.as_u16()),
        ));
    }

    // EXTRAIR IDENTIFICADOR

    let mp_id = resultado["id"]
        .as_str()
        .filter(|id| !id.is_empty())
        .ok_or((
            StatusCode::BAD_GATEWAY,
            "Mercado Pago nao retornou o ID".to_string(),
        ))?
        .to_string();

    // REGISTRAR IDENTIFICADOR EXTERNO

    sqlx::query(
        "UPDATE assinaturas
         SET mp_assinatura_id = $1,
             atualizado_em = NOW()
         WHERE id = $2",
    )
    .bind(&mp_id)
    .bind(assinatura_id)
    .execute(&state.db)
    .await
    .map_err(erro_banco)?;

    // EXTRAIR CHECKOUT

    let checkout_url = resultado["init_point"]
        .as_str()
        .filter(|url| checkout_valido(url))
        .ok_or((
            StatusCode::BAD_GATEWAY,
            "Endereco de checkout invalido".to_string(),
        ))?
        .to_string();

    // SALVAR CHECKOUT NO POSTGRESQL

    sqlx::query(
        "UPDATE assinaturas
         SET checkout_url = $1,
             atualizado_em = NOW()
         WHERE id = $2",
    )
    .bind(&checkout_url)
    .bind(assinatura_id)
    .execute(&state.db)
    .await
    .map_err(erro_banco)?;

    // CONFIRMAÇÃO NO TERMINAL

    println!(
        "Assinatura criada: usuario {}, assinatura {}",
        usuario_id, assinatura_id
    );

    // RETORNAR AO FRONTEND

    Ok(Json(AssinaturaResponse {
        id: assinatura_id,
        status: "pending".to_string(),
        checkout_url: Some(checkout_url),
    }))
}

// CONSULTAR ASSINATURA

pub async fn consultar_assinatura(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<StatusAssinaturaResponse>, ApiError> {
    let usuario_id = autenticar(&state, &headers).await?;

    // CONSULTAR PLANO

    let plano = sqlx::query_scalar::<_, String>(
        "SELECT plano
         FROM usuarios
         WHERE id = $1",
    )
    .bind(usuario_id)
    .fetch_one(&state.db)
    .await
    .map_err(erro_banco)?;

    // CONSULTAR ASSINATURA

    let registro = sqlx::query_as::<_, (i32, String, Option<String>)>(
        "SELECT id, status, checkout_url
             FROM assinaturas
             WHERE usuario_id = $1
             ORDER BY id DESC
             LIMIT 1",
    )
    .bind(usuario_id)
    .fetch_optional(&state.db)
    .await
    .map_err(erro_banco)?;

    let assinatura = registro.map(|(id, status, checkout_url)| AssinaturaResponse {
        id,
        status,
        checkout_url,
    });

    Ok(Json(StatusAssinaturaResponse { plano, assinatura }))
}

#[derive(Serialize)]
pub struct GerenciamentoResponse {
    plano: String,
    status: String,
    valor: String,
    acesso_ate: Option<String>,
    pode_cancelar: bool,
}

pub async fn gerenciar_assinatura(
    State(state): State<AppState>,

    headers: HeaderMap,
) -> Result<Json<GerenciamentoResponse>, ApiError> {
    let usuario_id = autenticar(&state, &headers).await?;

    // CONSULTAR PLANO REAL

    let plano = sqlx::query_scalar::<_, String>(
        "SELECT CASE

            WHEN EXISTS (
                SELECT 1
                FROM assinaturas
                WHERE usuario_id = $1
                AND acesso_ate > NOW()
            )

            THEN 'pro'
            ELSE 'free'

         END",
    )
    .bind(usuario_id)
    .fetch_one(&state.db)
    .await
    .map_err(erro_banco)?;

    // CONSULTAR ASSINATURA

    let assinatura = sqlx::query_as::<_, (String, String, Option<String>, bool)>(
        "SELECT
            status,
            valor::TEXT,
            acesso_ate::TEXT,
            mp_assinatura_id IS NOT NULL

         FROM assinaturas

         WHERE usuario_id = $1

         ORDER BY
            CASE
                WHEN status IN (
                    'pending',
                    'authorized',
                    'paused'
                ) THEN 0
                ELSE 1
            END,
            id DESC

         LIMIT 1",
    )
    .bind(usuario_id)
    .fetch_optional(&state.db)
    .await
    .map_err(erro_banco)?;

    match assinatura {
        Some((status, valor, acesso_ate, possui_id)) => {
            let pode_cancelar =
                possui_id && matches!(status.as_str(), "pending" | "authorized" | "paused");

            Ok(Json(GerenciamentoResponse {
                plano,
                status,
                valor,
                acesso_ate,
                pode_cancelar,
            }))
        }

        None => Ok(Json(GerenciamentoResponse {
            plano,
            status: "sem_assinatura".to_string(),
            valor: "0.00".to_string(),
            acesso_ate: None,
            pode_cancelar: false,
        })),
    }
}

pub async fn cancelar_assinatura(
    State(state): State<AppState>,

    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    // AUTENTICAR USUÁRIO

    let usuario_id = autenticar(&state, &headers).await?;

    // OBTER ACCESS TOKEN

    let access_token = env::var("MP_ACCESS_TOKEN").map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Mercado Pago nao configurado".to_string(),
        )
    })?;

    // BUSCAR ASSINATURA DO USUÁRIO

    let assinatura = sqlx::query_as::<_, (i32, String, String)>(
        "SELECT
            id,
            mp_assinatura_id,
            referencia_externa

         FROM assinaturas

         WHERE usuario_id = $1

         AND status IN (
             'pending',
             'authorized',
             'paused'
         )

         AND mp_assinatura_id IS NOT NULL

         ORDER BY id DESC

         LIMIT 1",
    )
    .bind(usuario_id)
    .fetch_optional(&state.db)
    .await
    .map_err(erro_banco)?;

    let (assinatura_id, mp_id, referencia) = assinatura.ok_or((
        StatusCode::NOT_FOUND,
        "Nenhuma assinatura disponivel para cancelar".to_string(),
    ))?;

    // VALIDAR IDENTIFICADOR

    if mp_id.is_empty()
        || mp_id.len() > 100
        || !mp_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "Identificador invalido".to_string(),
        ));
    }

    // CONSULTAR ASSINATURA REMOTA

    let atual = crate::processamento::consultar_assinatura_mp(&state, &mp_id)
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "Nao foi possivel consultar a assinatura".to_string(),
            )
        })?;

    // CONFIRMAR IDENTIDADE DA ASSINATURA

    if atual["id"].as_str() != Some(mp_id.as_str())
        || atual["external_reference"].as_str() != Some(referencia.as_str())
    {
        return Err((
            StatusCode::CONFLICT,
            "Dados da assinatura divergentes".to_string(),
        ));
    }

    // CANCELAR NO MERCADO PAGO

    let ja_cancelada = matches!(
        atual["status"].as_str(),
        Some("canceled") | Some("cancelled")
    );

    if !ja_cancelada {
        let body = json!({
            "status": "canceled"
        });

        let resposta = state
            .client
            .put(format!("{}/preapproval/{}", MP_API, mp_id))
            .bearer_auth(&access_token)
            .timeout(Duration::from_secs(30))
            .json(&body)
            .send()
            .await
            .map_err(|_| {
                (
                    StatusCode::BAD_GATEWAY,
                    "Nao foi possivel confirmar o cancelamento".to_string(),
                )
            })?;

        if !resposta.status().is_success() {
            eprintln!("Erro ao cancelar assinatura: HTTP {}", resposta.status());

            return Err((
                StatusCode::BAD_GATEWAY,
                "Cancelamento nao confirmado pelo Mercado Pago".to_string(),
            ));
        }

        let resultado: Value = resposta.json().await.map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "Resposta invalida do Mercado Pago".to_string(),
            )
        })?;

        if resultado["id"].as_str() != Some(mp_id.as_str())
            || !matches!(
                resultado["status"].as_str(),
                Some("canceled") | Some("cancelled")
            )
        {
            return Err((
                StatusCode::BAD_GATEWAY,
                "Cancelamento ainda nao confirmado".to_string(),
            ));
        }
    }

    // ATUALIZAR POSTGRESQL

    sqlx::query(
        "UPDATE assinaturas

         SET status = 'cancelled',

             checkout_url = NULL,

             atualizado_em = NOW()

         WHERE id = $1

         AND usuario_id = $2",
    )
    .bind(assinatura_id)
    .bind(usuario_id)
    .execute(&state.db)
    .await
    .map_err(erro_banco)?;

    // NÃO ALTERAR ACESSO_ATE
    // NÃO ALTERAR O PLANO DIRETAMENTE

    println!("============================");

    println!("ASSINATURA CANCELADA");

    println!("Usuario: {}", usuario_id);

    println!("Assinatura: {}", assinatura_id);

    println!("============================");

    Ok(Json(json!({

        "mensagem": "Renovacao cancelada com sucesso.",

        "status": "cancelled"

    })))
}
