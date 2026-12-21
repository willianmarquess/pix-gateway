use std::time::Duration;

use reqwest::{Url, header::HeaderValue};
use tokio::{sync::Mutex, time::Instant};

use super::{PspError, client::ApiPixClient};

struct CachedToken {
    authorization: HeaderValue,
    usable_until: Instant,
}

pub(super) struct TokenManager {
    token_url: Url,
    client_id: String,
    client_secret: String,
    cached: Mutex<Option<CachedToken>>,
}

impl TokenManager {
    pub(super) fn new(token_url: Url, client_id: String, client_secret: String) -> Self {
        Self {
            token_url,
            client_id,
            client_secret,
            cached: Mutex::new(None),
        }
    }

    pub(super) async fn authorization(
        &self,
        client: &ApiPixClient,
    ) -> Result<HeaderValue, PspError> {
        let mut cached = self.cached.lock().await;

        if let Some(token) = cached.as_ref() {
            if Instant::now() < token.usable_until {
                return Ok(token.authorization.clone());
            }
        }

        // Medimos desde antes da chamada para considerar sua duração.
        let requested_at = Instant::now();

        let response = client
            .request_token(&self.token_url, &self.client_id, &self.client_secret)
            .await?;

        if !response.token_type.eq_ignore_ascii_case("Bearer")
            || response.access_token.is_empty()
            || response
                .access_token
                .bytes()
                .any(|byte| byte.is_ascii_whitespace() || byte.is_ascii_control())
            || response.expires_in == 0
        {
            return Err(PspError::InvalidTokenResponse);
        }

        let lifetime = Duration::from_secs(response.expires_in);
        let margin = (lifetime / 10).min(Duration::from_secs(30));

        let usable_until = requested_at
            .checked_add(lifetime - margin)
            .filter(|deadline| *deadline > Instant::now())
            .ok_or(PspError::InvalidTokenResponse)?;

        let mut authorization = HeaderValue::from_str(&format!("Bearer {}", response.access_token))
            .map_err(|_| PspError::InvalidTokenResponse)?;

        authorization.set_sensitive(true);

        *cached = Some(CachedToken {
            authorization: authorization.clone(),
            usable_until,
        });

        Ok(authorization)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::*;

    fn manager() -> TokenManager {
        TokenManager::new(
            "https://authentication.invalid/oauth/token"
                .parse()
                .unwrap(),
            "test-client".to_owned(),
            "test-secret".to_owned(),
        )
    }

    async fn seed_token(manager: &TokenManager, value: &'static str) -> Instant {
        let deadline = Instant::now() + Duration::from_secs(300);
        let mut authorization = HeaderValue::from_static(value);
        authorization.set_sensitive(true);
        *manager.cached.lock().await = Some(CachedToken {
            authorization,
            usable_until: deadline,
        });
        deadline
    }

    #[tokio::test]
    async fn valid_cached_token_is_reused_without_extending_its_deadline() {
        let manager = manager();
        let deadline = seed_token(&manager, "Bearer cached-test-token").await;
        let client = ApiPixClient::new().unwrap();

        for _ in 0..2 {
            let authorization = manager.authorization(&client).await.unwrap();
            assert_eq!(authorization.to_str().unwrap(), "Bearer cached-test-token");
            assert!(authorization.is_sensitive());
        }

        assert_eq!(
            manager.cached.lock().await.as_ref().unwrap().usable_until,
            deadline
        );
    }

    #[tokio::test]
    async fn concurrent_reads_share_a_valid_cached_token() {
        let manager = Arc::new(manager());
        let deadline = seed_token(&manager, "Bearer shared-test-token").await;
        let client = Arc::new(ApiPixClient::new().unwrap());
        let mut tasks = tokio::task::JoinSet::new();

        for _ in 0..16 {
            let manager = Arc::clone(&manager);
            let client = Arc::clone(&client);
            tasks.spawn(async move { manager.authorization(&client).await.unwrap() });
        }

        while let Some(result) = tasks.join_next().await {
            let authorization = result.unwrap();
            assert_eq!(authorization.to_str().unwrap(), "Bearer shared-test-token");
            assert!(authorization.is_sensitive());
        }
        assert_eq!(
            manager.cached.lock().await.as_ref().unwrap().usable_until,
            deadline
        );
    }

    #[tokio::test]
    async fn separate_bindings_do_not_share_cached_tokens() {
        let first = manager();
        let second = manager();
        seed_token(&first, "Bearer first-binding-token").await;
        seed_token(&second, "Bearer second-binding-token").await;
        let client = ApiPixClient::new().unwrap();

        assert_eq!(
            first
                .authorization(&client)
                .await
                .unwrap()
                .to_str()
                .unwrap(),
            "Bearer first-binding-token"
        );
        assert_eq!(
            second
                .authorization(&client)
                .await
                .unwrap()
                .to_str()
                .unwrap(),
            "Bearer second-binding-token"
        );
    }
}
