mod pagamentos;
mod planos;
mod processamento;
mod rate_limit;
mod reconciliacao;
mod sincronizacao;
mod webhook;
use axum::middleware;

use argon2::{PasswordHash, PasswordVerifier};
use rate_limit::{RateLimiter, limitar_requisicoes};

use axum::http::HeaderMap;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use argon2::{
    Argon2,
    password_hash::{PasswordHasher, SaltString},
};

use rand_core::OsRng;

use axum::{
    Json, Router,
    extract::{Path, State},
    http::{HeaderValue, Method, StatusCode},
    routing::{get, post},
};
use sqlx::PgPool;
use sqlx::postgres::PgPoolOptions;

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::env;
use tower_http::cors::CorsLayer;

#[derive(Clone)]
struct AppState {
    client: reqwest::Client,
    api_key: String,
    model: String,
    db: PgPool,
}

#[derive(Deserialize)]
struct ResumoRequest {
    texto: String,
    cargo: String,
}

#[derive(Serialize)]
struct ResumoResponse {
    resumo: String,
}
#[derive(Deserialize)]
struct CadastroRequest {
    nome: String,
    email: String,
    senha: String,
}

#[derive(Serialize)]
struct CadastroResponse {
    mensagem: String,
    id: i32,
}
#[derive(Deserialize)]
struct LoginRequest {
    email: String,
    senha: String,
}

#[derive(Serialize)]
struct LoginResponse {
    mensagem: String,
    token: String,
    nome: String,
}

#[derive(Serialize)]
struct UsuarioResponse {
    id: i32,
    nome: String,
    email: String,
}
#[derive(Deserialize)]
struct CurriculoRequest {
    titulo: String,
    dados: Value,
}

#[derive(Serialize)]
struct CurriculoResponse {
    id: i32,
    mensagem: String,
}

#[derive(Serialize)]
struct CurriculoSalvo {
    id: i32,
    titulo: String,
    dados: Value,
}
#[derive(Serialize)]
struct PlanoResponse {
    plano: String,
    ia_utilizada: i32,
    ia_limite: i32,
    curriculos_utilizados: i64,
    curriculos_limite: Option<i32>,
}

#[tokio::main]
async fn main() {
    dotenvy::dotenv().ok();

    let api_key = env::var("GEMINI_API_KEY").expect("GEMINI_API_KEY nao encontrada no .env");

    let model = env::var("GEMINI_MODEL").unwrap_or_else(|_| "gemini-3.1-flash-lite".to_string());
    let database_url = env::var("DATABASE_URL").expect("DATABASE_URL nao encontrada no .env");

    let db = PgPoolOptions::new()
        .max_connections(5)
        .connect(&database_url)
        .await
        .expect("Erro ao conectar com PostgreSQL");

    println!("PostgreSQL conectado com sucesso!");
    let state = AppState {
        client: reqwest::Client::new(),
        api_key,
        model,
        db,
    };

    let frontend_url =
        env::var("FRONTEND_URL").unwrap_or_else(|_| "http://127.0.0.1:5500".to_string());

    let cors = CorsLayer::new()
        .allow_origin([
            HeaderValue::from_static("http://127.0.0.1:5500"),
            HeaderValue::from_static("http://localhost:5500"),
            HeaderValue::from_str(&frontend_url).expect("FRONTEND_URL invalida"),
        ])
        .allow_methods([Method::GET, Method::POST, Method::PUT, Method::DELETE])
        .allow_headers([
            axum::http::header::CONTENT_TYPE,
            axum::http::header::AUTHORIZATION,
        ]);

    // CONFIGURACAO DO RATE LIMITING

    let limite_geral = RateLimiter::new(120, 60);

    let limite_login = RateLimiter::new(5, 60);

    let limite_cadastro = RateLimiter::new(5, 600);

    let limite_ia = RateLimiter::new(5, 60);

    let limite_checkout = RateLimiter::new(5, 60);

    // INICIAR LIMPEZA AUTOMATICA

    limite_geral.iniciar_limpeza();

    limite_login.iniciar_limpeza();

    limite_cadastro.iniciar_limpeza();

    limite_ia.iniciar_limpeza();

    limite_checkout.iniciar_limpeza();
    let app = Router::new()
        .route("/", get(|| async { "CurriculoFlow API funcionando!" }))
        .route(
            "/api/resumo",
            post(melhorar_resumo).layer(middleware::from_fn_with_state(
                limite_ia,
                limitar_requisicoes,
            )),
        )
        .route(
            "/api/cadastro",
            post(cadastrar_usuario).layer(middleware::from_fn_with_state(
                limite_cadastro,
                limitar_requisicoes,
            )),
        )
        .route(
            "/api/login",
            post(login_usuario).layer(middleware::from_fn_with_state(
                limite_login,
                limitar_requisicoes,
            )),
        )
        .route("/api/me", get(usuario_logado))
        .route("/api/logout", post(logout_usuario))
        .route(
            "/api/curriculos",
            get(listar_curriculos).post(salvar_curriculo),
        )
        .route(
            "/api/curriculos/{id}",
            get(buscar_curriculo)
                .put(atualizar_curriculo)
                .delete(excluir_curriculo),
        )
        .route("/api/plano", get(consultar_limites))
        .route(
            "/api/assinatura",
            get(pagamentos::consultar_assinatura)
                .post(pagamentos::criar_assinatura)
                .layer(middleware::from_fn_with_state(
                    limite_checkout,
                    limitar_requisicoes,
                )),
        )
        .route(
            "/api/assinatura/gerenciar",
            get(pagamentos::gerenciar_assinatura),
        )
        .route(
            "/api/assinatura/cancelar",
            post(pagamentos::cancelar_assinatura),
        )
        .layer(middleware::from_fn_with_state(
            limite_geral,
            limitar_requisicoes,
        ))
        .route("/api/webhook/mercadopago", post(webhook::receber_webhook))
        .layer(cors)
        .with_state(state.clone());
    // PROCESSAMENTO DE EVENTOS
    tokio::spawn(processamento::processar_eventos(state.clone()));

    // RECONCILIACAO DE PAGAMENTOS
    tokio::spawn(reconciliacao::reconciliar_pagamentos(state.clone()));

    // VERIFICACAO DE ASSINATURAS EXPIRADAS
    tokio::spawn(planos::verificar_expiracoes(state.clone()));

    // SINCRONIZACAO DE ASSINATURAS
    tokio::spawn(sincronizacao::sincronizar_assinaturas(state.clone()));

    let porta = env::var("PORT").unwrap_or_else(|_| "3000".to_string());

    let endereco = format!("0.0.0.0:{}", porta);

    let listener = tokio::net::TcpListener::bind(&endereco).await.unwrap();

    println!("Servidor rodando em {}", endereco);

    println!("CurriculoFlow iniciado!");
    println!("http://127.0.0.1:3000");

    axum::serve(
        listener,
        app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
    )
    .await
    .unwrap();
}

async fn melhorar_resumo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(dados): Json<ResumoRequest>,
) -> Result<Json<ResumoResponse>, (StatusCode, String)> {
    let usuario_id = autenticar(&state, &headers).await?;

    if dados.texto.trim().is_empty()
        || dados.cargo.trim().is_empty()
        || dados.texto.chars().count() > 5000
        || dados.cargo.chars().count() > 150
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "Dados invalidos para gerar resumo".to_string(),
        ));
    }

    registrar_uso_ia(&state, usuario_id).await?;
    let prompt = format!(
        "Melhore o seguinte resumo profissional para um curriculo.
            Cargo desejado: {}
            Resumo original: {}

            Escreva em portugues brasileiro.
            Seja profissional, objetivo e natural.
            Nao invente experiencias ou qualificacoes.
            Retorne apenas o resumo melhorado.",
        dados.cargo, dados.texto
    );

    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        state.model
    );

    let body = json!({
        "contents": [
            {
                "parts": [
                    {
                        "text": prompt
                    }
                ]
            }
        ]
    });

    let response = state
        .client
        .post(&url)
        .header("x-goog-api-key", &state.api_key)
        .json(&body)
        .send()
        .await
        .map_err(|_| {
            (
                StatusCode::BAD_GATEWAY,
                "Erro ao conectar com o Gemini".to_string(),
            )
        })?;

    let status = response.status();

    let resultado: Value = response.json().await.map_err(|_| {
        (
            StatusCode::BAD_GATEWAY,
            "Resposta invalida do Gemini".to_string(),
        )
    })?;

    if !status.is_success() {
        println!("Erro Gemini: HTTP {}", status);
        println!("{}", resultado);

        return Err((
            StatusCode::BAD_GATEWAY,
            format!("Erro Gemini: HTTP {}", status),
        ));
    }

    let resumo = resultado["candidates"][0]["content"]["parts"]
        .as_array()
        .map(|parts| {
            parts
                .iter()
                .filter(|p| p["thought"].as_bool() != Some(true))
                .filter_map(|p| p["text"].as_str())
                .collect::<Vec<_>>()
                .join("\n")
        })
        .filter(|texto| !texto.trim().is_empty())
        .ok_or((
            StatusCode::BAD_GATEWAY,
            "Gemini nao retornou um resumo".to_string(),
        ))?;

    println!("Resumo gerado com sucesso!");

    Ok(Json(ResumoResponse { resumo }))
}

async fn cadastrar_usuario(
    State(state): State<AppState>,
    Json(dados): Json<CadastroRequest>,
) -> Result<Json<CadastroResponse>, (StatusCode, String)> {
    let nome = dados.nome.trim().to_string();
    let email = dados.email.trim().to_lowercase();

    if nome.is_empty() || nome.chars().count() > 150 {
        return Err((StatusCode::BAD_REQUEST, "Nome invalido".to_string()));
    }

    if !email.contains('@') || email.len() > 255 {
        return Err((StatusCode::BAD_REQUEST, "Email invalido".to_string()));
    }

    if dados.senha.chars().count() < 8 || dados.senha.len() > 1024 {
        return Err((
            StatusCode::BAD_REQUEST,
            "Senha deve ter pelo menos 8 caracteres e no maximo 1024 bytes".to_string(),
        ));
    }

    let senha = dados.senha;

    let senha_hash = tokio::task::spawn_blocking(move || {
        let salt = SaltString::generate(&mut OsRng);

        Argon2::default()
            .hash_password(senha.as_bytes(), &salt)
            .map(|hash| hash.to_string())
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao processar senha".to_string(),
        )
    })?
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao proteger senha".to_string(),
        )
    })?;

    let resultado = sqlx::query_scalar::<_, i32>(
        "INSERT INTO usuarios (nome, email, senha_hash)
            VALUES ($1, $2, $3)
            RETURNING id",
    )
    .bind(&nome)
    .bind(&email)
    .bind(&senha_hash)
    .fetch_one(&state.db)
    .await;

    match resultado {
        Ok(id) => {
            println!("Novo usuario cadastrado: ID {}", id);

            Ok(Json(CadastroResponse {
                mensagem: "Cadastro realizado com sucesso!".to_string(),
                id,
            }))
        }

        Err(erro) => {
            if let Some(db_erro) = erro.as_database_error() {
                if db_erro.code().as_deref() == Some("23505") {
                    return Err((StatusCode::CONFLICT, "Email ja cadastrado".to_string()));
                }
            }

            eprintln!("Falha ao cadastrar usuario");

            Err((
                StatusCode::INTERNAL_SERVER_ERROR,
                "Erro ao cadastrar usuario".to_string(),
            ))
        }
    }
}

async fn login_usuario(
    State(state): State<AppState>,
    Json(dados): Json<LoginRequest>,
) -> Result<Json<LoginResponse>, (StatusCode, String)> {
    let email = dados.email.trim().to_lowercase();

    if email.len() > 255 || dados.senha.len() > 1024 {
        return Err((StatusCode::BAD_REQUEST, "Dados invalidos".to_string()));
    }

    let usuario = sqlx::query_as::<_, (i32, String, String)>(
        "SELECT id, nome, senha_hash
            FROM usuarios
            WHERE email = $1",
    )
    .bind(&email)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao consultar usuario".to_string(),
        )
    })?;

    let (id, nome, senha_hash) = usuario.ok_or((
        StatusCode::UNAUTHORIZED,
        "Email ou senha incorretos".to_string(),
    ))?;

    let senha = dados.senha;

    let senha_correta = tokio::task::spawn_blocking(move || match PasswordHash::new(&senha_hash) {
        Ok(hash) => Argon2::default()
            .verify_password(senha.as_bytes(), &hash)
            .is_ok(),

        Err(_) => false,
    })
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao verificar senha".to_string(),
        )
    })?;

    if !senha_correta {
        return Err((
            StatusCode::UNAUTHORIZED,
            "Email ou senha incorretos".to_string(),
        ));
    }

    let token = format!("{}{}", Uuid::new_v4().simple(), Uuid::new_v4().simple());

    let token_hash = format!("{:x}", Sha256::digest(token.as_bytes()));

    sqlx::query(
        "INSERT INTO sessoes
            (token_hash, usuario_id, expira_em)
            VALUES ($1, $2, NOW() + INTERVAL '24 hours')",
    )
    .bind(&token_hash)
    .bind(id)
    .execute(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao criar sessao".to_string(),
        )
    })?;

    println!("Login realizado: usuario {}", id);

    Ok(Json(LoginResponse {
        mensagem: "Login realizado com sucesso!".to_string(),
        token,
        nome,
    }))
}

async fn usuario_logado(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<UsuarioResponse>, (StatusCode, String)> {
    let token = headers
        .get("authorization")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.strip_prefix("Bearer "))
        .ok_or((
            StatusCode::UNAUTHORIZED,
            "Usuario nao autenticado".to_string(),
        ))?;

    let token_hash = format!("{:x}", Sha256::digest(token.as_bytes()));

    let usuario = sqlx::query_as::<_, (i32, String, String)>(
        "SELECT u.id, u.nome, u.email
            FROM usuarios u
            INNER JOIN sessoes s
            ON s.usuario_id = u.id
            WHERE s.token_hash = $1
            AND s.expira_em > NOW()",
    )
    .bind(&token_hash)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao consultar sessao".to_string(),
        )
    })?;

    let (id, nome, email) = usuario.ok_or((
        StatusCode::UNAUTHORIZED,
        "Sessao invalida ou expirada".to_string(),
    ))?;

    Ok(Json(UsuarioResponse { id, nome, email }))
}
async fn logout_usuario(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<StatusCode, (StatusCode, String)> {
    let token = headers
        .get("authorization")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.strip_prefix("Bearer "))
        .ok_or((
            StatusCode::UNAUTHORIZED,
            "Usuario nao autenticado".to_string(),
        ))?;

    let token_hash = format!("{:x}", Sha256::digest(token.as_bytes()));

    sqlx::query("DELETE FROM sessoes WHERE token_hash = $1")
        .bind(token_hash)
        .execute(&state.db)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Erro ao encerrar sessao".to_string(),
            )
        })?;

    println!("Sessao encerrada com sucesso!");

    Ok(StatusCode::NO_CONTENT)
}
async fn autenticar(state: &AppState, headers: &HeaderMap) -> Result<i32, (StatusCode, String)> {
    let token = headers
        .get("authorization")
        .and_then(|valor| valor.to_str().ok())
        .and_then(|valor| valor.strip_prefix("Bearer "))
        .ok_or((
            StatusCode::UNAUTHORIZED,
            "Usuario nao autenticado".to_string(),
        ))?;

    let token_hash = format!("{:x}", Sha256::digest(token.as_bytes()));

    let usuario_id = sqlx::query_scalar::<_, i32>(
        "SELECT usuario_id FROM sessoes
            WHERE token_hash = $1
            AND expira_em > NOW()",
    )
    .bind(token_hash)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao consultar sessao".to_string(),
        )
    })?;

    usuario_id.ok_or((
        StatusCode::UNAUTHORIZED,
        "Sessao invalida ou expirada".to_string(),
    ))
}

async fn salvar_curriculo(
    State(state): State<AppState>,
    headers: HeaderMap,
    Json(dados): Json<CurriculoRequest>,
) -> Result<Json<CurriculoResponse>, (StatusCode, String)> {
    let usuario_id = autenticar(&state, &headers).await?;

    validar_curriculo(&dados)?;

    let erro_banco = |_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao salvar curriculo".to_string(),
        )
    };

    let mut tx = state.db.begin().await.map_err(erro_banco)?;

    let plano = sqlx::query_scalar::<_, String>(
        "SELECT plano FROM usuarios
            WHERE id = $1
            FOR UPDATE",
    )
    .bind(usuario_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(erro_banco)?;

    if plano == "free" {
        let quantidade = sqlx::query_scalar::<_, i64>(
            "SELECT COUNT(*) FROM curriculos
                WHERE usuario_id = $1",
        )
        .bind(usuario_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(erro_banco)?;

        if quantidade >= 3 {
            return Err((
                StatusCode::FORBIDDEN,
                "O plano Free permite ate 3 curriculos.".to_string(),
            ));
        }
    }

    let id = sqlx::query_scalar::<_, i32>(
        "INSERT INTO curriculos
            (usuario_id, titulo, dados)
            VALUES ($1, $2, $3)
            RETURNING id",
    )
    .bind(usuario_id)
    .bind(dados.titulo.trim())
    .bind(dados.dados)
    .fetch_one(&mut *tx)
    .await
    .map_err(erro_banco)?;

    tx.commit().await.map_err(erro_banco)?;

    Ok(Json(CurriculoResponse {
        id,
        mensagem: "Curriculo salvo com sucesso!".to_string(),
    }))
}

fn validar_curriculo(dados: &CurriculoRequest) -> Result<(), (StatusCode, String)> {
    if dados.titulo.trim().is_empty()
        || dados.titulo.chars().count() > 150
        || !dados.dados.is_object()
        || dados.dados.to_string().len() > 100_000
    {
        return Err((
            StatusCode::BAD_REQUEST,
            "Dados do curriculo invalidos".to_string(),
        ));
    }

    Ok(())
}

async fn listar_curriculos(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<Vec<CurriculoSalvo>>, (StatusCode, String)> {
    let usuario_id = autenticar(&state, &headers).await?;

    let registros = sqlx::query_as::<_, (i32, String, Value)>(
        "SELECT id, titulo, dados
            FROM curriculos
            WHERE usuario_id = $1
            ORDER BY id DESC",
    )
    .bind(usuario_id)
    .fetch_all(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao listar curriculos".to_string(),
        )
    })?;

    let curriculos = registros
        .into_iter()
        .map(|(id, titulo, dados)| CurriculoSalvo { id, titulo, dados })
        .collect();

    Ok(Json(curriculos))
}

async fn buscar_curriculo(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    headers: HeaderMap,
) -> Result<Json<CurriculoSalvo>, (StatusCode, String)> {
    let usuario_id = autenticar(&state, &headers).await?;

    let registro = sqlx::query_as::<_, (i32, String, Value)>(
        "SELECT id, titulo, dados
            FROM curriculos
            WHERE id = $1 AND usuario_id = $2",
    )
    .bind(id)
    .bind(usuario_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao buscar curriculo".to_string(),
        )
    })?;

    let (id, titulo, dados) = registro.ok_or((
        StatusCode::NOT_FOUND,
        "Curriculo nao encontrado".to_string(),
    ))?;

    Ok(Json(CurriculoSalvo { id, titulo, dados }))
}

async fn atualizar_curriculo(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    headers: HeaderMap,
    Json(dados): Json<CurriculoRequest>,
) -> Result<Json<CurriculoResponse>, (StatusCode, String)> {
    let usuario_id = autenticar(&state, &headers).await?;

    validar_curriculo(&dados)?;

    let resultado = sqlx::query(
        "UPDATE curriculos
            SET titulo = $1, dados = $2
            WHERE id = $3 AND usuario_id = $4",
    )
    .bind(dados.titulo.trim())
    .bind(dados.dados)
    .bind(id)
    .bind(usuario_id)
    .execute(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao atualizar curriculo".to_string(),
        )
    })?;

    if resultado.rows_affected() == 0 {
        return Err((
            StatusCode::NOT_FOUND,
            "Curriculo nao encontrado".to_string(),
        ));
    }

    Ok(Json(CurriculoResponse {
        id,
        mensagem: "Curriculo atualizado com sucesso!".to_string(),
    }))
}

async fn excluir_curriculo(
    State(state): State<AppState>,
    Path(id): Path<i32>,
    headers: HeaderMap,
) -> Result<StatusCode, (StatusCode, String)> {
    let usuario_id = autenticar(&state, &headers).await?;

    let resultado = sqlx::query(
        "DELETE FROM curriculos
            WHERE id = $1 AND usuario_id = $2",
    )
    .bind(id)
    .bind(usuario_id)
    .execute(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao excluir curriculo".to_string(),
        )
    })?;

    if resultado.rows_affected() == 0 {
        return Err((
            StatusCode::NOT_FOUND,
            "Curriculo nao encontrado".to_string(),
        ));
    }

    Ok(StatusCode::NO_CONTENT)
}
async fn consultar_plano(
    state: &AppState,
    usuario_id: i32,
) -> Result<String, (StatusCode, String)> {
    sqlx::query_scalar::<_, String>("SELECT plano FROM usuarios WHERE id = $1")
        .bind(usuario_id)
        .fetch_one(&state.db)
        .await
        .map_err(|_| {
            (
                StatusCode::INTERNAL_SERVER_ERROR,
                "Erro ao consultar plano".to_string(),
            )
        })
}

async fn registrar_uso_ia(state: &AppState, usuario_id: i32) -> Result<(), (StatusCode, String)> {
    let plano = consultar_plano(state, usuario_id).await?;

    let limite: i32 = if plano == "pro" { 50 } else { 5 };

    let resultado = sqlx::query_scalar::<_, i32>(
        "INSERT INTO uso_ia
            (usuario_id, data, quantidade)
            VALUES ($1, CURRENT_DATE, 1)

            ON CONFLICT (usuario_id, data)

            DO UPDATE SET
            quantidade = uso_ia.quantidade + 1

            WHERE uso_ia.quantidade < $2

            RETURNING quantidade",
    )
    .bind(usuario_id)
    .bind(limite)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao registrar uso da IA".to_string(),
        )
    })?;

    match resultado {
        Some(_) => Ok(()),

        None => Err((
            StatusCode::TOO_MANY_REQUESTS,
            "Voce atingiu seu limite diario de IA.".to_string(),
        )),
    }
}

async fn consultar_limites(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<PlanoResponse>, (StatusCode, String)> {
    let usuario_id = autenticar(&state, &headers).await?;

    let plano = consultar_plano(&state, usuario_id).await?;

    let ia_utilizada = sqlx::query_scalar::<_, i32>(
        "SELECT quantidade FROM uso_ia
            WHERE usuario_id = $1
            AND data = CURRENT_DATE",
    )
    .bind(usuario_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao consultar uso".to_string(),
        )
    })?
    .unwrap_or(0);

    let curriculos_utilizados = sqlx::query_scalar::<_, i64>(
        "SELECT COUNT(*) FROM curriculos
                WHERE usuario_id = $1",
    )
    .bind(usuario_id)
    .fetch_one(&state.db)
    .await
    .map_err(|_| {
        (
            StatusCode::INTERNAL_SERVER_ERROR,
            "Erro ao consultar curriculos".to_string(),
        )
    })?;

    let ia_limite = if plano == "pro" { 50 } else { 5 };

    let curriculos_limite = if plano == "pro" { None } else { Some(3) };

    Ok(Json(PlanoResponse {
        plano,
        ia_utilizada,
        ia_limite,
        curriculos_utilizados,
        curriculos_limite,
    }))
}
