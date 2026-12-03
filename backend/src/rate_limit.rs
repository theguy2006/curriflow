use axum::{
    Json,
    extract::{ConnectInfo, Request, State},
    http::{StatusCode, header},
    middleware::Next,
    response::{IntoResponse, Response},
};

use serde_json::json;

use std::{
    collections::{HashMap, VecDeque},
    net::{IpAddr, SocketAddr},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

const MAX_IPS: usize = 10_000;

#[derive(Clone)]
pub struct RateLimiter {
    registros: Arc<Mutex<HashMap<IpAddr, VecDeque<Instant>>>>,
    limite: usize,
    janela: Duration,
}

impl RateLimiter {
    // CRIAR RATE LIMITER

    pub fn new(limite: usize, segundos: u64) -> Self {
        assert!(limite > 0);
        assert!(segundos > 0);

        Self {
            registros: Arc::new(Mutex::new(HashMap::new())),
            limite,
            janela: Duration::from_secs(segundos),
        }
    }

    // VERIFICAR LIMITE

    pub fn verificar(&self, ip: IpAddr) -> Result<(), u64> {
        let mut registros = self
            .registros
            .lock()
            .unwrap_or_else(|erro| erro.into_inner());

        let agora = Instant::now();

        // PROTEGER MEMORIA DO SERVIDOR

        if !registros.contains_key(&ip) && registros.len() >= MAX_IPS {
            return Err(60);
        }

        let requisicoes = registros.entry(ip).or_default();

        // REMOVER REQUISICOES EXPIRADAS

        while let Some(primeira) = requisicoes.front() {
            if agora.duration_since(*primeira) >= self.janela {
                requisicoes.pop_front();
            } else {
                break;
            }
        }

        // VERIFICAR LIMITE ATINGIDO

        if requisicoes.len() >= self.limite {
            let primeira = requisicoes.front().unwrap();

            let restante = self.janela.saturating_sub(agora.duration_since(*primeira));

            let segundos = restante.as_secs() + u64::from(restante.subsec_nanos() > 0);

            return Err(segundos.max(1));
        }

        // REGISTRAR NOVA REQUISICAO

        requisicoes.push_back(agora);

        Ok(())
    }

    // LIMPAR REGISTROS EXPIRADOS

    pub fn limpar_expirados(&self) {
        let mut registros = self
            .registros
            .lock()
            .unwrap_or_else(|erro| erro.into_inner());

        let agora = Instant::now();

        registros.retain(|_, requisicoes| {
            while let Some(primeira) = requisicoes.front() {
                if agora.duration_since(*primeira) >= self.janela {
                    requisicoes.pop_front();
                } else {
                    break;
                }
            }

            !requisicoes.is_empty()
        });
    }

    // INICIAR LIMPEZA AUTOMATICA

    pub fn iniciar_limpeza(&self) {
        let limiter = self.clone();

        tokio::spawn(async move {
            let mut intervalo = tokio::time::interval(Duration::from_secs(60));

            loop {
                intervalo.tick().await;

                limiter.limpar_expirados();
            }
        });
    }
}

// MIDDLEWARE DE RATE LIMITING

pub async fn limitar_requisicoes(
    State(limiter): State<RateLimiter>,
    ConnectInfo(endereco): ConnectInfo<SocketAddr>,
    request: Request,
    next: Next,
) -> Response {
    let ip = endereco.ip();

    match limiter.verificar(ip) {
        Ok(()) => next.run(request).await,

        Err(segundos) => (
            StatusCode::TOO_MANY_REQUESTS,
            [(header::RETRY_AFTER, segundos.to_string())],
            Json(json!({
                "sucesso": false,
                "erro": "RATE_LIMIT_EXCEEDED",
                "mensagem": "Muitas requisicoes. Tente novamente mais tarde.",
                "tentar_novamente_em": segundos
            })),
        )
            .into_response(),
    }
}

// TESTES UNITARIOS

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permite_requisicoes_dentro_do_limite() {
        let limiter = RateLimiter::new(3, 60);

        let ip: IpAddr = "127.0.0.1".parse().unwrap();

        assert!(limiter.verificar(ip).is_ok());
        assert!(limiter.verificar(ip).is_ok());
        assert!(limiter.verificar(ip).is_ok());
    }

    #[test]
    fn bloqueia_apos_limite() {
        let limiter = RateLimiter::new(2, 60);

        let ip: IpAddr = "127.0.0.1".parse().unwrap();

        assert!(limiter.verificar(ip).is_ok());
        assert!(limiter.verificar(ip).is_ok());
        assert!(limiter.verificar(ip).is_err());
    }

    #[test]
    fn ips_possuem_limites_independentes() {
        let limiter = RateLimiter::new(1, 60);

        let ip1: IpAddr = "127.0.0.1".parse().unwrap();
        let ip2: IpAddr = "127.0.0.2".parse().unwrap();

        assert!(limiter.verificar(ip1).is_ok());
        assert!(limiter.verificar(ip1).is_err());
        assert!(limiter.verificar(ip2).is_ok());
    }

    #[test]
    fn libera_apos_expiracao() {
        let limiter = RateLimiter::new(1, 1);

        let ip: IpAddr = "127.0.0.1".parse().unwrap();

        assert!(limiter.verificar(ip).is_ok());
        assert!(limiter.verificar(ip).is_err());

        std::thread::sleep(Duration::from_millis(1100));

        assert!(limiter.verificar(ip).is_ok());
    }

    #[test]
    fn limpa_registros_expirados() {
        let limiter = RateLimiter::new(1, 1);

        let ip: IpAddr = "127.0.0.1".parse().unwrap();

        assert!(limiter.verificar(ip).is_ok());

        std::thread::sleep(Duration::from_millis(1100));

        limiter.limpar_expirados();

        let registros = limiter.registros.lock().unwrap();

        assert!(registros.is_empty());
    }
}
