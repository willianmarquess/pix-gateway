use std::time::Duration;

use reqwest::{
    Client, StatusCode, Url,
    header::{AUTHORIZATION, HeaderValue},
    redirect::Policy,
};

use super::{
    PspError,
    cob::{CobResponse, CreateCobRequest},
};
use serde::Deserialize;

pub(super) struct ApiPixClient {
    http: Client,
}

#[derive(Deserialize)]
pub(super) struct TokenResponse {
    pub(super) access_token: String,
    pub(super) token_type: String,
    pub(super) expires_in: u64,
}

impl ApiPixClient {
    pub(super) fn new() -> Result<Self, PspError> {
        let http = Client::builder()
            .connect_timeout(Duration::from_secs(3))
            .timeout(Duration::from_secs(10))
            .redirect(Policy::none())
            .retry(reqwest::retry::never())
            .build()?;

        Ok(Self { http })
    }

    pub(super) async fn request_token(
        &self,
        token_url: &reqwest::Url,
        client_id: &str,
        client_secret: &str,
    ) -> Result<TokenResponse, PspError> {
        let response = self
            .http
            .post(token_url.clone())
            .form(&[
                ("grant_type", "client_credentials"),
                ("client_id", client_id),
                ("client_secret", client_secret),
            ])
            .send()
            .await?;

        if !response.status().is_success() {
            return Err(PspError::AuthenticationStatus(response.status().as_u16()));
        }

        response
            .json::<TokenResponse>()
            .await
            .map_err(|_| PspError::InvalidTokenResponse)
    }

    pub(super) async fn create_charge(
        &self,
        base_url: &Url,
        txid: &str,
        authorization: HeaderValue,
        body: &CreateCobRequest,
    ) -> Result<CobResponse, PspError> {
        if !(26..=35).contains(&txid.len())
            || !txid.bytes().all(|byte| byte.is_ascii_alphanumeric())
        {
            return Err(PspError::InvalidChargeRequest(
                "txid must contain 26 to 35 alphanumeric characters",
            ));
        }

        let mut url = base_url.clone();

        url.path_segments_mut()
            .map_err(|_| PspError::Configuration("PSP_BASE_URL"))?
            .pop_if_empty()
            .push("cob")
            .push(txid);

        let request = self
            .http
            .put(url)
            .header(AUTHORIZATION, authorization)
            .json(body)
            .build()
            .map_err(PspError::ChargeRequestBuild)?;

        let response = self
            .http
            .execute(request)
            .await
            .map_err(PspError::ChargeTransport)?;

        if response.status() != StatusCode::CREATED {
            return Err(PspError::ChargeHttpStatus(response.status().as_u16()));
        }

        let cob = response
            .json::<CobResponse>()
            .await
            .map_err(|_| PspError::InvalidChargeResponse)?;

        cob.validate(txid)?;

        Ok(cob)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn token_response_reads_oauth_fields_and_accepts_extra_metadata() {
        let response: TokenResponse = serde_json::from_str(
            r#"{
            "access_token":"test-token",
            "token_type":"Bearer",
            "expires_in":3600,
            "scope":"cob.read cob.write"
        }"#,
        )
        .unwrap();

        assert_eq!(response.access_token, "test-token");
        assert_eq!(response.token_type, "Bearer");
        assert_eq!(response.expires_in, 3600);
    }

    #[test]
    fn token_response_requires_explicit_validity() {
        let result = serde_json::from_str::<TokenResponse>(
            r#"{
            "access_token":"test-token",
            "token_type":"Bearer"
        }"#,
        );

        assert!(result.is_err());
    }

    #[test]
    fn token_response_rejects_negative_validity() {
        let result = serde_json::from_str::<TokenResponse>(
            r#"{
            "access_token":"test-token",
            "token_type":"Bearer",
            "expires_in":-1
        }"#,
        );

        assert!(result.is_err());
    }

    #[tokio::test]
    async fn invalid_txid_is_rejected_before_building_or_sending_the_request() {
        let client = ApiPixClient::new().unwrap();
        // This URL cannot be used for an HTTP request, even if validation regresses.
        let base_url: Url = "mailto:test@example.invalid".parse().unwrap();
        let charge = crate::charge::Charge::new(
            "charge-1".to_owned(),
            "merchant-1".to_owned(),
            "operation-123".to_owned(),
            crate::charge::ChargePurpose::Purchase { amount_cents: 1000 },
        )
        .unwrap();
        let body = CreateCobRequest::from_charge(&charge, "test-key", 60, None).unwrap();

        for txid in [
            "a".repeat(25),
            "a".repeat(36),
            "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
            format!("{}!", "a".repeat(25)),
            "é".repeat(16),
        ] {
            let result = client
                .create_charge(
                    &base_url,
                    &txid,
                    HeaderValue::from_static("Bearer test-token"),
                    &body,
                )
                .await;

            assert!(matches!(result, Err(PspError::InvalidChargeRequest(_))));
        }
    }
}
