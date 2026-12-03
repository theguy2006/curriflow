use crate::AppState;

use axum::{
    Json,
    extract::{Query, State},
    http::{HeaderMap, StatusCode},
};

use hmac::{Hmac, Mac};
use serde_json::Value;
use sha2::Sha256;

use std::{collections::HashMap, env};

type HmacSha256 = Hmac<Sha256>;

type ApiError = (StatusCode, String);

// ERRO DE AUTENTICAÇÃO

fn assinatura_invalida() -> ApiError {
    (
        StatusCode::UNAUTHORIZED,
        "Assinatura do webhook invalida".to_string(),
    )
}

// VALIDAR ASSINATURA DO MERCADO PAGO

fn validar_assinatura(headers: &HeaderMap, recurso_id: &str) -> Result<String, ApiError> {
    // OBTER SEGREDO DO .ENV

    let segredo = env::var("MP_WEBHOOK_SECRET").map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Webhook nao configurado".to_string(),
        )
    })?;

    if segredo.trim().is_empty() {
        return Err((
            StatusCode::INTERNAL_SERVER_ERROR,
            "Segredo do webhook vazio".to_string(),
        ));
    }

    // OBTER X-SIGNATURE

    let assinatura = headers
        .get("x-signature")
        .and_then(|valor| valor.to_str().ok())
        .ok_or_else(assinatura_invalida)?;

    // OBTER X-REQUEST-ID

    let request_id = headers
        .get("x-request-id")
        .and_then(|valor| valor.to_str().ok())
        .filter(|valor| !valor.is_empty())
        .ok_or_else(assinatura_invalida)?;

    // EXTRAIR TIMESTAMP E HASH

    let mut timestamp = None;

    let mut hash_recebido = None;

    for parte in assinatura.split(',') {
        if let Some((chave, valor)) = parte.trim().split_once('=') {
            match chave.trim() {
                "ts" => {
                    timestamp = Some(valor.trim());
                }

                "v1" => {
                    hash_recebido = Some(valor.trim());
                }

                _ => {}
            }
        }
    }

    let timestamp = timestamp.ok_or_else(assinatura_invalida)?;

    let hash_recebido = hash_recebido.ok_or_else(assinatura_invalida)?;

    if timestamp.parse::<u64>().is_err() {
        return Err(assinatura_invalida());
    }

    // MONTAR MANIFESTO

    let manifesto = format!(
        "id:{};request-id:{};ts:{};",
        recurso_id.to_ascii_lowercase(),
        request_id,
        timestamp
    );

    // DECODIFICAR HASH

    let hash_bytes = hex::decode(hash_recebido).map_err(|_| assinatura_invalida())?;

    // CALCULAR HMAC-SHA256

    let mut mac =
        HmacSha256::new_from_slice(segredo.as_bytes()).map_err(|_| assinatura_invalida())?;

    mac.update(manifesto.as_bytes());

    // VALIDAR ASSINATURA

    mac.verify_slice(&hash_bytes)
        .map_err(|_| assinatura_invalida())?;

    Ok(request_id.to_string())
}

// RECEBER WEBHOOK

pub async fn receber_webhook(
    State(state): State<AppState>,

    Query(parametros): Query<HashMap<String, String>>,

    headers: HeaderMap,

    Json(dados): Json<Value>,
) -> Result<StatusCode, ApiError> {
    // IDENTIFICAR RECURSO

    let recurso_id = parametros
        .get("data.id")
        .filter(|id| {
            !id.is_empty()
                && id.len() <= 255
                && id
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        })
        .ok_or((
            StatusCode::BAD_REQUEST,
            "Identificador do recurso invalido".to_string(),
        ))?;

    // VALIDAR ORIGEM DA NOTIFICAÇÃO

    let request_id = validar_assinatura(&headers, recurso_id)?;

    // IDENTIFICAR TIPO DE EVENTO

    let tipo = dados["type"].as_str().unwrap_or("desconhecido");

    // FILTRAR EVENTOS

    match tipo {
        "subscription_preapproval" | "subscription_authorized_payment" | "payment" => {}

        _ => {
            println!("Webhook ignorado: tipo nao utilizado");

            return Ok(StatusCode::OK);
        }
    }

    // REGISTRAR EVENTO NO POSTGRESQL

    let resultado = sqlx::query(
        "INSERT INTO eventos_mercadopago (
            tipo,
            recurso_id,
            request_id
        )

        VALUES ($1, $2, $3)

        ON CONFLICT (
            tipo,
            request_id,
            recurso_id
        )

        DO NOTHING",
    )
    .bind(tipo)
    .bind(recurso_id)
    .bind(&request_id)
    .execute(&state.db)
    .await
    .map_err(|erro| {
        eprintln!("Erro ao registrar webhook: {}", erro);

        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao registrar notificacao".to_string(),
        )
    })?;

    // EXIBIR RESULTADO NO TERMINAL

    if resultado.rows_affected() > 0 {
        println!("============================");

        println!("WEBHOOK MERCADO PAGO");

        println!("Assinatura validada!");

        println!("Tipo: {}", tipo);

        println!("Recurso: {}", recurso_id);

        println!("Evento registrado no PostgreSQL");

        println!("============================");
    } else {
        println!("Notificacao duplicada ignorada");
    }

    // CONFIRMAR RECEBIMENTO

    Ok(StatusCode::OK)
}
