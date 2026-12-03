use crate::AppState;

use std::time::Duration;

// VERIFICAR ASSINATURAS EXPIRADAS

pub async fn verificar_expiracoes(state: AppState) {
    loop {
        let resultado = sqlx::query(
            "UPDATE usuarios AS u

             SET plano = 'free'

             WHERE u.plano = 'pro'

             AND NOT EXISTS (

                 SELECT 1

                 FROM assinaturas AS a

                 WHERE a.usuario_id = u.id

                 AND a.acesso_ate > NOW()

             )",
        )
        .execute(&state.db)
        .await;

        match resultado {
            Ok(resultado) => {
                let quantidade = resultado.rows_affected();

                if quantidade > 0 {
                    println!("{} usuario(s) retornaram ao plano Free", quantidade);
                }
            }

            Err(erro) => {
                eprintln!("Erro ao verificar expiracoes: {}", erro);
            }
        }

        // VERIFICAR A CADA 60 SEGUNDOS

        tokio::time::sleep(Duration::from_secs(60)).await;
    }
}
