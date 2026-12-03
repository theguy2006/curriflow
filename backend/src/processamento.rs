use crate::AppState;

use serde_json::Value;

use std::env;
use std::time::Duration;

const MP_API: &str = "https://api.mercadopago.com";

// CONSULTAR API

async fn consultar_mp(state: &AppState, rota: &str) -> Result<Value, String> {
    let token =
        env::var("MP_ACCESS_TOKEN").map_err(|_| "Access Token nao configurado".to_string())?;

    let resposta = state
        .client
        .get(format!("{}{}", MP_API, rota))
        .bearer_auth(token)
        .timeout(Duration::from_secs(20))
        .send()
        .await
        .map_err(|_| "Erro de comunicacao com Mercado Pago".to_string())?;

    let status = resposta.status();

    if !status.is_success() {
        return Err(format!("Mercado Pago retornou HTTP {}", status));
    }

    resposta
        .json::<Value>()
        .await
        .map_err(|_| "Resposta invalida do Mercado Pago".to_string())
}

// VALIDAR IDENTIFICADOR

fn validar_id(id: &str) -> Result<(), String> {
    if id.is_empty()
        || id.len() > 100
        || !id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Identificador invalido".to_string());
    }

    Ok(())
}

// CONVERTER ID JSON

fn extrair_id(valor: &Value) -> Result<String, String> {
    let id = if let Some(numero) = valor.as_u64() {
        numero.to_string()
    } else if let Some(texto) = valor.as_str() {
        texto.to_string()
    } else {
        return Err("ID nao encontrado".to_string());
    };

    validar_id(&id)?;

    Ok(id)
}

// VALIDAR VALOR DE R$ 14,90

fn valor_correto(valor: &Value) -> bool {
    let texto = match valor {
        Value::Number(numero) => numero.to_string(),

        Value::String(texto) => texto.clone(),

        _ => return false,
    };

    matches!(texto.as_str(), "14.9" | "14.90")
}

// CONSULTAR ASSINATURA

pub async fn consultar_assinatura_mp(state: &AppState, id: &str) -> Result<Value, String> {
    validar_id(id)?;

    consultar_mp(state, &format!("/preapproval/{}", id)).await
}

// CONSULTAR FATURA

pub async fn consultar_fatura_mp(state: &AppState, id: &str) -> Result<Value, String> {
    validar_id(id)?;

    consultar_mp(state, &format!("/authorized_payments/{}", id)).await
}

// CONSULTAR PAGAMENTO

pub async fn consultar_pagamento_mp(state: &AppState, id: &str) -> Result<Value, String> {
    validar_id(id)?;

    consultar_mp(state, &format!("/v1/payments/{}", id)).await
}

// PROCESSAR FATURA RECORRENTE

pub async fn processar_fatura(state: &AppState, fatura_id: &str) -> Result<(), String> {
    println!("Consultando fatura: {}", fatura_id);

    // IDENTIFICAR VENDEDOR

    let collector_id =
        env::var("MP_COLLECTOR_ID").map_err(|_| "ID do vendedor nao configurado".to_string())?;

    let collector_id = collector_id.trim();

    // CONSULTAR FATURA

    let fatura = consultar_fatura_mp(state, fatura_id).await?;

    if extrair_id(&fatura["id"])? != fatura_id {
        return Err("ID da fatura divergente".to_string());
    }

    // IDENTIFICAR ASSINATURA

    let mp_assinatura_id = extrair_id(&fatura["preapproval_id"])?;

    // IDENTIFICAR PAGAMENTO

    let pagamento_id = extrair_id(&fatura["payment"]["id"])?;

    // CONSULTAR PAGAMENTO REAL

    let pagamento = consultar_pagamento_mp(state, &pagamento_id).await?;

    if extrair_id(&pagamento["id"])? != pagamento_id {
        return Err("ID do pagamento divergente".to_string());
    }

    // VALIDAR STATUS

    if pagamento["status"].as_str() != Some("approved") {
        return Err("Pagamento ainda nao aprovado".to_string());
    }

    if pagamento["status_detail"].as_str() != Some("accredited") {
        return Err("Pagamento ainda nao creditado".to_string());
    }

    // VALIDAR MOEDA

    if pagamento["currency_id"].as_str() != Some("BRL")
        || fatura["currency_id"].as_str() != Some("BRL")
    {
        return Err("Moeda incorreta".to_string());
    }

    // VALIDAR VALOR

    if !valor_correto(&pagamento["transaction_amount"])
        || !valor_correto(&fatura["transaction_amount"])
    {
        return Err("Valor do pagamento incorreto".to_string());
    }

    // VALIDAR VENDEDOR

    let vendedor_pagamento = extrair_id(&pagamento["collector_id"])?;

    if vendedor_pagamento != collector_id {
        return Err("Vendedor incorreto".to_string());
    }

    // VERIFICAR ESTORNOS

    let valor_estornado = pagamento["transaction_amount_refunded"]
        .as_f64()
        .or_else(|| {
            pagamento["transaction_amount_refunded"]
                .as_str()
                .and_then(|v| v.parse::<f64>().ok())
        });

    if valor_estornado != Some(0.0) {
        return Err("Pagamento estornado ou nao verificavel".to_string());
    }

    // CONSULTAR ASSINATURA NO MERCADO PAGO

    let assinatura_mp = consultar_assinatura_mp(state, &mp_assinatura_id).await?;

    if extrair_id(&assinatura_mp["id"])? != mp_assinatura_id {
        return Err("ID da assinatura divergente".to_string());
    }

    if extrair_id(&assinatura_mp["collector_id"])? != collector_id {
        return Err("Vendedor da assinatura incorreto".to_string());
    }

    let referencia = assinatura_mp["external_reference"]
        .as_str()
        .ok_or("Referencia externa nao encontrada".to_string())?;

    // LOCALIZAR ASSINATURA NO POSTGRESQL

    let registro = sqlx::query_as::<_, (i32, i32)>(
        "SELECT id, usuario_id
         FROM assinaturas
         WHERE mp_assinatura_id = $1
         AND referencia_externa = $2",
    )
    .bind(&mp_assinatura_id)
    .bind(referencia)
    .fetch_optional(&state.db)
    .await
    .map_err(|_| "Erro ao consultar assinatura local".to_string())?;

    let (assinatura_id, usuario_id) =
        registro.ok_or("Assinatura local nao encontrada".to_string())?;

    // DATA DE APROVAÇÃO

    let aprovado_em = pagamento["date_approved"]
        .as_str()
        .ok_or("Data de aprovacao nao encontrada".to_string())?;

    // INICIAR TRANSAÇÃO

    let mut tx = state
        .db
        .begin()
        .await
        .map_err(|_| "Erro ao iniciar transacao".to_string())?;

    // BLOQUEAR USUÁRIO DURANTE A ATUALIZAÇÃO

    sqlx::query(
        "SELECT id FROM usuarios
     WHERE id = $1
     FOR UPDATE",
    )
    .bind(usuario_id)
    .fetch_one(&mut *tx)
    .await
    .map_err(|_| "Erro ao bloquear usuario".to_string())?;

    // REGISTRAR PAGAMENTO

    let resultado = sqlx::query(
        "INSERT INTO pagamentos (
        assinatura_id,
        mp_pagamento_id,
        mp_fatura_id,
        valor,
        moeda,
        status,
        aprovado_em
    )

    VALUES (
        $1,
        $2,
        $3,
        14.90,
        'BRL',
        'approved',
        CAST($4 AS TEXT)::TIMESTAMPTZ
    )

    ON CONFLICT DO NOTHING",
    )
    .bind(assinatura_id)
    .bind(&pagamento_id)
    .bind(fatura_id)
    .bind(aprovado_em)
    .execute(&mut *tx)
    .await
    .map_err(|erro| format!("Erro ao registrar pagamento: {}", erro))?;

    // IMPEDIR ATIVAÇÃO DUPLICADA

    if resultado.rows_affected() == 0 {
        tx.rollback()
            .await
            .map_err(|_| "Erro ao encerrar transacao".to_string())?;

        println!("Pagamento ja registrado");

        return Ok(());
    }

    // ATUALIZAR VALIDADE DA ASSINATURA

    sqlx::query(
        "UPDATE assinaturas

     SET acesso_ate = GREATEST(
         COALESCE(acesso_ate, '-infinity'::TIMESTAMPTZ),
         CAST($1 AS TEXT)::TIMESTAMPTZ + INTERVAL '1 month'
     ),

     atualizado_em = NOW()

     WHERE id = $2",
    )
    .bind(aprovado_em)
    .bind(assinatura_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| "Erro ao atualizar validade da assinatura".to_string())?;

    // ATUALIZAR PLANO DO USUÁRIO

    sqlx::query(
        "UPDATE usuarios

     SET plano = CASE

         WHEN EXISTS (
             SELECT 1
             FROM assinaturas
             WHERE usuario_id = $1
             AND acesso_ate > NOW()
         )

         THEN 'pro'

         ELSE 'free'

     END

     WHERE id = $1",
    )
    .bind(usuario_id)
    .execute(&mut *tx)
    .await
    .map_err(|_| "Erro ao atualizar plano do usuario".to_string())?;

    // CONFIRMAR TRANSAÇÃO

    tx.commit()
        .await
        .map_err(|_| "Erro ao confirmar transacao".to_string())?;

    // EXIBIR RESULTADO

    println!("============================");
    println!("PAGAMENTO CONFIRMADO");
    println!("Usuario: {}", usuario_id);
    println!("Assinatura: {}", assinatura_id);
    println!("Pagamento: {}", pagamento_id);
    println!("Valor: R$ 14,90");
    println!("Validade e plano atualizados!");
    println!("============================");

    Ok(())
}

// REVALIDAR PAGAMENTO JA REGISTRADO
async fn revalidar_pagamento(state: &AppState, pagamento_id: &str) -> Result<(), String> {
    let registro = sqlx::query_as::<_, (i32, i32)>(
        "SELECT a.id, a.usuario_id FROM pagamentos p
         JOIN assinaturas a ON a.id = p.assinatura_id
         WHERE p.mp_pagamento_id = $1",
    )
    .bind(pagamento_id)
    .fetch_optional(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    let Some((assinatura_id, usuario_id)) = registro else {
        // A fatura recorrente e responsavel pelo registro inicial.
        return Ok(());
    };
    let dados = consultar_pagamento_mp(state, pagamento_id).await?;
    let collector =
        env::var("MP_COLLECTOR_ID").map_err(|_| "Vendedor nao configurado".to_string())?;
    if extrair_id(&dados["id"])? != pagamento_id
        || extrair_id(&dados["collector_id"])? != collector.trim()
        || dados["currency_id"].as_str() != Some("BRL")
        || !valor_correto(&dados["transaction_amount"])
    {
        return Err("Dados do pagamento divergentes".to_string());
    }
    let remoto = dados["status"]
        .as_str()
        .ok_or("Status ausente".to_string())?;
    let devolvido = dados["transaction_amount_refunded"]
        .as_f64()
        .or_else(|| dados["transaction_amount_refunded"].as_str()?.parse().ok())
        .filter(|v| v.is_finite() && *v >= 0.0 && *v <= 14.90)
        .ok_or("Valor devolvido nao verificavel".to_string())?;
    let status = match remoto {
        "refunded" => "refunded",
        "charged_back" => "charged_back",
        "in_mediation" => "in_mediation",
        "cancelled" | "canceled" => "cancelled",
        "rejected" => "rejected",
        "approved" if devolvido > 0.0 => "partially_refunded",
        "approved" if dados["status_detail"].as_str() == Some("accredited") => "approved",
        "approved" | "pending" | "in_process" | "authorized" => "under_review",
        _ => return Err(format!("Status desconhecido: {}", remoto)),
    };
    let mut tx = state.db.begin().await.map_err(|e| e.to_string())?;
    sqlx::query("SELECT id FROM usuarios WHERE id = $1 FOR UPDATE")
        .bind(usuario_id)
        .fetch_one(&mut *tx)
        .await
        .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE pagamentos SET status = $1,
        valor_estornado = CAST($2 AS TEXT)::NUMERIC,
        atualizado_em = NOW(), ultima_consulta_mp = NOW()
        WHERE mp_pagamento_id = $3 AND assinatura_id = $4",
    )
    .bind(status)
    .bind(format!("{:.2}", devolvido))
    .bind(pagamento_id)
    .bind(assinatura_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE assinaturas SET acesso_ate = (
        SELECT MAX(aprovado_em + INTERVAL '1 month') FROM pagamentos
        WHERE assinatura_id = $1 AND status = 'approved' AND valor_estornado = 0
        ), atualizado_em = NOW() WHERE id = $1",
    )
    .bind(assinatura_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    sqlx::query(
        "UPDATE usuarios SET plano = CASE WHEN EXISTS (
        SELECT 1 FROM assinaturas WHERE usuario_id = $1 AND acesso_ate > NOW()
        ) THEN 'pro' ELSE 'free' END WHERE id = $1",
    )
    .bind(usuario_id)
    .execute(&mut *tx)
    .await
    .map_err(|e| e.to_string())?;
    tx.commit().await.map_err(|e| e.to_string())?;
    println!("Pagamento {} revalidado: {}", pagamento_id, status);
    Ok(())
}

// CONSULTA PERIODICA: recupera alteracoes mesmo sem notificacao.
async fn revisar_pagamentos(state: &AppState) -> Result<(), String> {
    let ids = sqlx::query_scalar::<_, String>(
        "SELECT mp_pagamento_id FROM pagamentos
        WHERE (ultima_consulta_mp IS NULL OR ultima_consulta_mp < NOW() - INTERVAL '30 minutes')
        ORDER BY ultima_consulta_mp ASC NULLS FIRST, id LIMIT 10",
    )
    .fetch_all(&state.db)
    .await
    .map_err(|e| e.to_string())?;
    for id in ids {
        // Registrar tentativa para evitar que falhas bloqueiem os demais registros.
        sqlx::query("UPDATE pagamentos SET ultima_consulta_mp = NOW() WHERE mp_pagamento_id = $1")
            .bind(&id)
            .execute(&state.db)
            .await
            .map_err(|e| e.to_string())?;
        if let Err(e) = revalidar_pagamento(state, &id).await {
            eprintln!("Falha ao revisar pagamento {}: {}", id, e);
        }
    }
    Ok(())
}

// PROCESSAR EVENTOS PENDENTES

pub async fn processar_eventos(state: AppState) {
    loop {
        let eventos = sqlx::query_as::<_, (i64, String, String)>(
            "SELECT id, recurso_id, tipo
             FROM eventos_mercadopago
             WHERE processado = FALSE
             AND tipo IN ('subscription_authorized_payment', 'payment')
             AND (
                 ultima_tentativa IS NULL
                 OR ultima_tentativa < NOW() - INTERVAL '5 minutes'
             )
             ORDER BY id
             LIMIT 20",
        )
        .fetch_all(&state.db)
        .await;

        match eventos {
            Ok(eventos) => {
                for (evento_id, recurso_id, tipo) in eventos {
                    let resultado = if tipo == "payment" {
                        revalidar_pagamento(&state, &recurso_id).await
                    } else {
                        processar_fatura(&state, &recurso_id).await
                    };

                    let (processado, erro) = match resultado {
                        Ok(()) => (true, None),

                        Err(erro) => {
                            eprintln!("Evento {}: {}", evento_id, erro);

                            (false, Some(erro))
                        }
                    };

                    if let Err(erro_banco) = sqlx::query(
                        "UPDATE eventos_mercadopago
                         SET processado = $1,
                             ultimo_erro = $2,
                             ultima_tentativa = NOW(),
                             tentativas = tentativas + 1
                         WHERE id = $3",
                    )
                    .bind(processado)
                    .bind(erro)
                    .bind(evento_id)
                    .execute(&state.db)
                    .await
                    {
                        eprintln!("Erro ao atualizar evento: {}", erro_banco);
                    }
                }
            }

            Err(erro) => {
                eprintln!("Erro ao consultar eventos: {}", erro);
            }
        }

        if let Err(e) = revisar_pagamentos(&state).await {
            eprintln!("Erro na revisao periodica: {}", e);
        }
        tokio::time::sleep(Duration::from_secs(15)).await;
    }
}
