use crate::AppState;
use crate::processamento::processar_fatura;

use serde_json::Value;
use std::env;
use std::time::Duration;

const MP_API: &str = "https://api.mercadopago.com";

// CONSULTAR FATURAS DA ASSINATURA

async fn reconciliar_assinatura(state: &AppState, mp_id: &str) -> Result<(), String> {
    let token =
        env::var("MP_ACCESS_TOKEN").map_err(|_| "Access Token nao configurado".to_string())?;

    let mut offset = 0_u64;
    let limite = 50_u64;

    loop {
        let resposta = state
            .client
            .get(format!("{}/authorized_payments/search", MP_API))
            .bearer_auth(&token)
            .query(&[
                ("preapproval_id", mp_id.to_string()),
                ("offset", offset.to_string()),
                ("limit", limite.to_string()),
            ])
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|erro| format!("Erro de comunicacao: {}", erro))?;

        if !resposta.status().is_success() {
            return Err(format!("Mercado Pago retornou HTTP {}", resposta.status()));
        }

        let dados: Value = resposta
            .json()
            .await
            .map_err(|_| "Resposta invalida".to_string())?;

        let resultados = dados["results"]
            .as_array()
            .ok_or("Lista de faturas nao encontrada".to_string())?;

        if resultados.is_empty() {
            break;
        }

        for fatura in resultados {
            // VALIDAR ASSINATURA

            if fatura["preapproval_id"].as_str() != Some(mp_id) {
                continue;
            }

            // IDENTIFICAR FATURA

            let fatura_id = match &fatura["id"] {
                Value::Number(numero) => numero.to_string(),

                Value::String(texto) => texto.clone(),

                _ => continue,
            };

            // VERIFICAR PAGAMENTO EXISTENTE

            let existe = sqlx::query_scalar::<_, bool>(
                "SELECT EXISTS (
                    SELECT 1
                    FROM pagamentos
                    WHERE mp_fatura_id = $1
                )",
            )
            .bind(&fatura_id)
            .fetch_one(&state.db)
            .await
            .map_err(|erro| erro.to_string())?;

            if existe {
                continue;
            }

            // IGNORAR FATURAS SEM PAGAMENTO APROVADO

            if fatura["payment"]["status"].as_str() != Some("approved") {
                continue;
            }

            println!("Pagamento ausente encontrado: {}", fatura_id);

            // REUTILIZAR PROCESSAMENTO FINANCEIRO

            processar_fatura(state, &fatura_id).await?;

            println!("Fatura {} reconciliada!", fatura_id);

            tokio::time::sleep(Duration::from_millis(500)).await;
        }

        offset += resultados.len() as u64;

        if let Some(total) = dados["paging"]["total"].as_u64() {
            if offset >= total {
                break;
            }
        } else if (resultados.len() as u64) < limite {
            break;
        }

        tokio::time::sleep(Duration::from_millis(500)).await;
    }

    Ok(())
}

// EXECUTAR RECONCILIAÇÃO AUTOMÁTICA

pub async fn reconciliar_pagamentos(state: AppState) {
    println!("Reconciliacao de pagamentos iniciada!");

    loop {
        let assinaturas = sqlx::query_as::<_, (i32, String)>(
            "SELECT id, mp_assinatura_id

             FROM assinaturas

             WHERE mp_assinatura_id IS NOT NULL

             AND (
                 ultima_reconciliacao IS NULL

                 OR ultima_reconciliacao <
                    NOW() - INTERVAL '1 hour'
             )

             ORDER BY
                 ultima_reconciliacao ASC NULLS FIRST,
                 id ASC

             LIMIT 20",
        )
        .fetch_all(&state.db)
        .await;

        match assinaturas {
            Ok(assinaturas) => {
                for (id, mp_id) in assinaturas {
                    let resultado = reconciliar_assinatura(&state, &mp_id).await;

                    let erro = match resultado {
                        Ok(()) => {
                            println!("Reconciliacao concluida: {}", id);

                            None
                        }

                        Err(erro) => {
                            eprintln!("Erro na reconciliacao {}: {}", id, erro);

                            Some(erro)
                        }
                    };

                    let atualizacao = sqlx::query(
                        "UPDATE assinaturas

                         SET ultima_reconciliacao = NOW(),

                             erro_reconciliacao = $1

                         WHERE id = $2",
                    )
                    .bind(erro)
                    .bind(id)
                    .execute(&state.db)
                    .await;

                    if let Err(erro) = atualizacao {
                        eprintln!("Erro ao atualizar reconciliacao: {}", erro);
                    }

                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            }

            Err(erro) => {
                eprintln!("Erro ao consultar assinaturas: {}", erro);
            }
        }

        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
