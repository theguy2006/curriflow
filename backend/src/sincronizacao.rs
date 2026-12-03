use crate::AppState;
use crate::processamento::consultar_assinatura_mp;

use std::env;
use std::time::Duration;

// SINCRONIZAR ASSINATURA INDIVIDUAL

async fn sincronizar_assinatura(
    state: &AppState,

    id: i32,

    mp_id: &str,

    referencia: &str,

    versao: &str,
) -> Result<(), String> {
    // CONSULTAR MERCADO PAGO

    let dados = consultar_assinatura_mp(state, mp_id).await?;

    // VALIDAR IDENTIDADE

    if dados["id"].as_str() != Some(mp_id) {
        return Err("ID da assinatura divergente".to_string());
    }

    if dados["external_reference"].as_str() != Some(referencia) {
        return Err("Referencia externa divergente".to_string());
    }

    // VALIDAR VENDEDOR

    let collector_id =
        env::var("MP_COLLECTOR_ID").map_err(|_| "ID do vendedor nao configurado".to_string())?;

    let vendedor = match &dados["collector_id"] {
        serde_json::Value::Number(numero) => numero.to_string(),

        serde_json::Value::String(texto) => texto.clone(),

        _ => {
            return Err("Vendedor nao identificado".to_string());
        }
    };

    if vendedor != collector_id.trim() {
        return Err("Vendedor incorreto".to_string());
    }

    // OBTER STATUS

    let status_mp = dados["status"]
        .as_str()
        .ok_or("Status nao encontrado".to_string())?;

    // NORMALIZAR STATUS

    let status = match status_mp {
        "pending" => "pending",

        "authorized" => "authorized",

        "paused" => "paused",

        "canceled" | "cancelled" => "cancelled",

        _ => {
            return Err(format!("Status desconhecido: {}", status_mp));
        }
    };

    // ATUALIZAR BANCO DE DADOS

    let resultado = sqlx::query(
        "UPDATE assinaturas

         SET status = $1,

             checkout_url = CASE
                 WHEN $1 = 'cancelled' THEN NULL
                 ELSE checkout_url
             END,

             atualizado_em = NOW(),

             erro_sincronizacao = NULL

         WHERE id = $2

         AND atualizado_em = CAST($3 AS TIMESTAMPTZ)

         AND status IN (
             'pending',
             'authorized',
             'paused'
         )",
    )
    .bind(status)
    .bind(id)
    .bind(versao)
    .execute(&state.db)
    .await
    .map_err(|erro| format!("Erro ao atualizar assinatura: {}", erro))?;

    if resultado.rows_affected() > 0 {
        println!("Assinatura {} sincronizada: {}", id, status);
    }

    // PRESERVAR ACESSO JÁ PAGO

    // Nao alterar acesso_ate.
    // Nao liberar Pro apenas pela autorizacao.

    Ok(())
}

// SINCRONIZAÇÃO AUTOMÁTICA

pub async fn sincronizar_assinaturas(state: AppState) {
    println!("Sincronizacao de assinaturas iniciada!");

    loop {
        // BUSCAR ASSINATURAS PENDENTES DE CONSULTA

        let assinaturas = sqlx::query_as::<_, (i32, String, String, String)>(
            "SELECT

                id,

                mp_assinatura_id,

                referencia_externa,

                atualizado_em::TEXT

             FROM assinaturas

             WHERE mp_assinatura_id IS NOT NULL

             AND status IN (
                 'pending',
                 'authorized',
                 'paused'
             )

             AND (
                 ultima_sincronizacao IS NULL

                 OR ultima_sincronizacao <
                    NOW() - INTERVAL '5 minutes'
             )

             ORDER BY
                ultima_sincronizacao ASC NULLS FIRST,
                id ASC

             LIMIT 20",
        )
        .fetch_all(&state.db)
        .await;

        match assinaturas {
            Ok(assinaturas) => {
                for (id, mp_id, referencia, versao) in assinaturas {
                    // REGISTRAR TENTATIVA

                    let tentativa = sqlx::query(
                        "UPDATE assinaturas

                         SET ultima_sincronizacao = NOW()

                         WHERE id = $1

                         AND status IN (
                             'pending',
                             'authorized',
                             'paused'
                         )",
                    )
                    .bind(id)
                    .execute(&state.db)
                    .await;

                    match tentativa {
                        Ok(resultado) if resultado.rows_affected() > 0 => {}

                        Ok(_) => continue,

                        Err(erro) => {
                            eprintln!("Erro ao registrar tentativa: {}", erro);

                            continue;
                        }
                    }

                    // SINCRONIZAR

                    let resultado =
                        sincronizar_assinatura(&state, id, &mp_id, &referencia, &versao).await;

                    // TRATAR ERROS

                    if let Err(erro) = resultado {
                        eprintln!("Erro na assinatura {}: {}", id, erro);

                        let registro = sqlx::query(
                            "UPDATE assinaturas

                             SET erro_sincronizacao = $1

                             WHERE id = $2

                             AND atualizado_em =
                                 CAST($3 AS TIMESTAMPTZ)",
                        )
                        .bind(&erro)
                        .bind(id)
                        .bind(&versao)
                        .execute(&state.db)
                        .await;

                        if let Err(erro_banco) = registro {
                            eprintln!("Erro ao registrar falha: {}", erro_banco);
                        }
                    }

                    // INTERVALO ENTRE CONSULTAS

                    tokio::time::sleep(Duration::from_millis(500)).await;
                }
            }

            Err(erro) => {
                eprintln!("Erro ao buscar assinaturas: {}", erro);
            }
        }

        // AGUARDAR PRÓXIMO CICLO

        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
