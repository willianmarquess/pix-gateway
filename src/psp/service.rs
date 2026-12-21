use super::cob::{CreateCobRequest, WithdrawalParameters};
use super::{PspError, auth::TokenManager, client::ApiPixClient};
use crate::charge::Charge;
use reqwest::Url;
use std::env;
use uuid::Uuid;

#[derive(Debug)]
pub(crate) struct IssuedCharge {
    pub(crate) txid: String,
    pub(crate) location: String,
    pub(crate) pix_copy_and_paste: String,
}

struct PspBinding {
    id: String,
    base_url: Url,
    pix_key: String,
    tokens: TokenManager,
    withdrawal_parameters: Option<WithdrawalParameters>,
}

pub(crate) struct PspService {
    binding: PspBinding,
    client: ApiPixClient,
}

impl PspService {
    pub(crate) fn from_env() -> Result<Self, PspError> {
        let binding_id = required("PSP_BINDING_ID")?;
        let base_url = required_url("PSP_BASE_URL")?;
        let token_url = required_url("PSP_TOKEN_URL")?;
        let pix_key = required("PSP_PIX_KEY")?;
        let client_id = required("PSP_CLIENT_ID")?;
        let client_secret = required("PSP_CLIENT_SECRET")?;
        let withdrawal_parameters = withdrawal_parameters(
            optional("MERCHANT_CASH_AGENT_CATEGORY")?.as_deref(),
            optional("MERCHANT_CASH_FACILITATOR_ISPB")?.as_deref(),
        )?;

        Ok(Self {
            binding: PspBinding {
                id: binding_id,
                base_url,
                pix_key,
                tokens: TokenManager::new(token_url, client_id, client_secret),
                withdrawal_parameters,
            },
            client: ApiPixClient::new()?,
        })
    }

    pub(crate) async fn authenticate(&self, binding_id: &str) -> Result<(), PspError> {
        let binding = self.resolve_binding(binding_id)?;

        binding.tokens.authorization(&self.client).await?;

        Ok(())
    }

    pub(crate) async fn create_charge(
        &self,
        binding_id: &str,
        charge: &Charge,
        expiration_seconds: u32,
    ) -> Result<IssuedCharge, PspError> {
        let binding = self.resolve_binding(binding_id)?;
        let txid = charge_txid(charge)?;

        let request = CreateCobRequest::from_charge(
            charge,
            &binding.pix_key,
            expiration_seconds,
            binding.withdrawal_parameters.as_ref(),
        )?;
        let authorization = binding.tokens.authorization(&self.client).await?;
        let response = self
            .client
            .create_charge(&binding.base_url, &txid, authorization, &request)
            .await?;

        Ok(IssuedCharge {
            txid: response.txid,
            location: response.location,
            pix_copy_and_paste: response.pix_copia_e_cola,
        })
    }

    fn resolve_binding(&self, binding_id: &str) -> Result<&PspBinding, PspError> {
        if self.binding.id != binding_id {
            return Err(PspError::UnknownBinding(binding_id.to_owned()));
        }

        Ok(&self.binding)
    }
}

fn charge_txid(charge: &Charge) -> Result<String, PspError> {
    let id = Uuid::parse_str(charge.id()).map_err(|_| {
        PspError::InvalidChargeRequest("charge id must be a UUID to derive a stable txid")
    })?;
    Ok(id.simple().to_string())
}

fn optional(name: &'static str) -> Result<Option<String>, PspError> {
    match env::var(name) {
        Ok(value) => Ok(Some(value)),
        Err(env::VarError::NotPresent) => Ok(None),
        Err(_) => Err(PspError::Configuration(name)),
    }
}

fn withdrawal_parameters(
    category: Option<&str>,
    facilitator_ispb: Option<&str>,
) -> Result<Option<WithdrawalParameters>, PspError> {
    match (category, facilitator_ispb) {
        (None, None) => Ok(None),
        (Some(category), Some(ispb)) => WithdrawalParameters::new(category, ispb).map(Some),
        (None, Some(_)) => Err(PspError::Configuration("MERCHANT_CASH_AGENT_CATEGORY")),
        (Some(_), None) => Err(PspError::Configuration("MERCHANT_CASH_FACILITATOR_ISPB")),
    }
}

fn required(name: &'static str) -> Result<String, PspError> {
    let value = env::var(name).map_err(|_| PspError::Configuration(name))?;

    if value.trim().is_empty() {
        return Err(PspError::Configuration(name));
    }

    Ok(value)
}

fn required_url(name: &'static str) -> Result<Url, PspError> {
    let url: Url = required(name)?
        .parse()
        .map_err(|_| PspError::Configuration(name))?;

    if !matches!(url.scheme(), "http" | "https")
        || url.host_str().is_none()
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(PspError::Configuration(name));
    }

    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn service() -> PspService {
        PspService {
            binding: PspBinding {
                id: "0001".to_owned(),
                base_url: "https://psp.invalid/".parse().unwrap(),
                pix_key: "test-pix-key".to_owned(),
                tokens: TokenManager::new(
                    "https://authentication.invalid/oauth/token"
                        .parse()
                        .unwrap(),
                    "test-client".to_owned(),
                    "test-secret".to_owned(),
                ),
                withdrawal_parameters: None,
            },
            client: ApiPixClient::new().unwrap(),
        }
    }

    #[test]
    fn configured_binding_resolves_to_its_own_destination_and_key() {
        let service = service();
        let binding = service.resolve_binding("0001").unwrap();

        assert_eq!(binding.base_url.as_str(), "https://psp.invalid/");
        assert_eq!(binding.pix_key, "test-pix-key");
    }

    #[tokio::test]
    async fn unknown_binding_is_rejected_before_authentication() {
        let result = service().authenticate("0002").await;

        match result {
            Err(PspError::UnknownBinding(id)) => assert_eq!(id, "0002"),
            other => panic!("Expected unknown binding, got {other:?}"),
        }
    }

    fn charge(purpose: crate::charge::ChargePurpose) -> Charge {
        Charge::new(
            "01234567-89ab-cdef-0123-456789abcdef".to_owned(),
            "merchant-1".to_owned(),
            "order-1".to_owned(),
            purpose,
        )
        .unwrap()
    }

    #[test]
    fn txid_is_stable_and_derived_from_the_persisted_charge_id() {
        let charge = charge(crate::charge::ChargePurpose::Purchase { amount_cents: 1000 });
        let txid = charge_txid(&charge).unwrap();
        assert_eq!(txid, "0123456789abcdef0123456789abcdef");
        assert_eq!(charge_txid(&charge).unwrap(), txid);
    }

    #[tokio::test]
    async fn creation_rejects_unknown_binding_before_authentication() {
        let charge = charge(crate::charge::ChargePurpose::Purchase { amount_cents: 1000 });
        assert!(matches!(
            service().create_charge("unknown", &charge, 60).await,
            Err(PspError::UnknownBinding(_))
        ));
    }

    #[tokio::test]
    async fn invalid_charge_id_is_rejected_before_authentication() {
        let charge = Charge::new(
            "not-a-uuid".to_owned(),
            "merchant-1".to_owned(),
            "order-1".to_owned(),
            crate::charge::ChargePurpose::Purchase { amount_cents: 1000 },
        )
        .unwrap();
        assert!(matches!(
            service().create_charge("0001", &charge, 60).await,
            Err(PspError::InvalidChargeRequest(_))
        ));
    }

    #[tokio::test]
    async fn invalid_expiration_is_rejected_before_authentication() {
        let charge = charge(crate::charge::ChargePurpose::Purchase { amount_cents: 1000 });
        assert!(matches!(
            service().create_charge("0001", &charge, 0).await,
            Err(PspError::InvalidChargeRequest(_))
        ));
    }

    #[tokio::test]
    async fn missing_cash_enrollment_is_rejected_before_authentication() {
        let charge = charge(crate::charge::ChargePurpose::Withdrawal { amount_cents: 1000 });
        assert!(matches!(
            service().create_charge("0001", &charge, 60).await,
            Err(PspError::Configuration("MERCHANT_CASH_ENROLLMENT"))
        ));
    }

    #[tokio::test]
    async fn unsupported_change_category_is_rejected_before_authentication() {
        let mut service = service();
        service.binding.withdrawal_parameters =
            Some(WithdrawalParameters::new("other_legal_entity", "12345678").unwrap());
        let charge = charge(crate::charge::ChargePurpose::Change {
            purchase_cents: 1000,
            withdrawal_cents: 500,
        });
        assert!(matches!(
            service.create_charge("0001", &charge, 60).await,
            Err(PspError::InvalidChargeRequest(_))
        ));
    }

    #[test]
    fn cash_enrollment_is_optional_but_partial_or_invalid_settings_are_rejected() {
        assert!(withdrawal_parameters(None, None).unwrap().is_none());
        assert!(
            withdrawal_parameters(Some("commercial_establishment"), Some("12345678"))
                .unwrap()
                .is_some()
        );
        assert!(matches!(
            withdrawal_parameters(None, Some("12345678")),
            Err(PspError::Configuration("MERCHANT_CASH_AGENT_CATEGORY"))
        ));
        assert!(matches!(
            withdrawal_parameters(Some("correspondent"), None),
            Err(PspError::Configuration("MERCHANT_CASH_FACILITATOR_ISPB"))
        ));
        for (category, ispb) in [
            ("", "12345678"),
            ("AGPSS", "12345678"),
            ("correspondent", ""),
        ] {
            assert!(withdrawal_parameters(Some(category), Some(ispb)).is_err());
        }
    }
}
