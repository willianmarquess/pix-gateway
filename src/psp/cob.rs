use serde::{Deserialize, Serialize};

use crate::charge::{Charge, ChargePurpose};

use super::PspError;

#[derive(Serialize)]
pub(super) struct CreateCobRequest {
    calendario: Calendar,
    chave: String,
    valor: ChargeValue,
}

#[derive(Serialize)]
struct Calendar {
    expiracao: u32,
}

#[derive(Serialize)]
struct ChargeValue {
    original: String,

    #[serde(rename = "modalidadeAlteracao")]
    change_mode: u8,

    #[serde(skip_serializing_if = "Option::is_none")]
    retirada: Option<Withdrawal>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Withdrawal {
    Saque(WithdrawalDetails),
    Troco(WithdrawalDetails),
}

#[derive(Serialize)]
struct WithdrawalDetails {
    valor: String,

    #[serde(rename = "modalidadeAlteracao")]
    change_mode: u8,

    #[serde(rename = "modalidadeAgente")]
    agent_mode: &'static str,

    #[serde(rename = "prestadorDoServicoDeSaque")]
    facilitator_ispb: String,
}

#[derive(Debug, Deserialize)]
pub(super) struct CobResponse {
    pub(super) txid: String,
    pub(super) status: String,
    pub(super) location: String,

    #[serde(rename = "pixCopiaECola")]
    pub(super) pix_copia_e_cola: String,
}

pub(super) struct WithdrawalParameters {
    agent_category: AgentCategory,
    facilitator_ispb: String,
}

#[derive(Clone, Copy)]
enum AgentCategory {
    CommercialEstablishment,
    Correspondent,
    OtherLegalEntity,
    Facilitator,
}

impl AgentCategory {
    fn api_code(self) -> &'static str {
        match self {
            Self::CommercialEstablishment => "AGTEC",
            Self::Correspondent | Self::OtherLegalEntity => "AGTOT",
            Self::Facilitator => "AGFSS",
        }
    }

    fn supports_change(self) -> bool {
        matches!(self, Self::CommercialEstablishment | Self::Correspondent)
    }
}

impl WithdrawalParameters {
    // Temporary merchant enrollment, supplied by env until onboarding is implemented.
    pub(super) fn new(category: &str, facilitator_ispb: &str) -> Result<Self, PspError> {
        let agent_category = match category {
            "commercial_establishment" => AgentCategory::CommercialEstablishment,
            "correspondent" => AgentCategory::Correspondent,
            "other_legal_entity" => AgentCategory::OtherLegalEntity,
            "facilitator" => AgentCategory::Facilitator,
            _ => return Err(PspError::Configuration("MERCHANT_CASH_AGENT_CATEGORY")),
        };

        if facilitator_ispb.len() != 8
            || !facilitator_ispb
                .bytes()
                .all(|byte| byte.is_ascii_digit() || byte.is_ascii_uppercase())
        {
            return Err(PspError::Configuration("MERCHANT_CASH_FACILITATOR_ISPB"));
        }

        Ok(Self {
            agent_category,
            facilitator_ispb: facilitator_ispb.to_owned(),
        })
    }
}

impl CreateCobRequest {
    pub(super) fn from_charge(
        charge: &Charge,
        pix_key: &str,
        expiration_seconds: u32,
        withdrawal_parameters: Option<&WithdrawalParameters>,
    ) -> Result<Self, PspError> {
        if expiration_seconds == 0 {
            return Err(PspError::InvalidChargeRequest(
                "expiration must be greater than zero",
            ));
        }

        if pix_key.trim().is_empty() {
            return Err(PspError::Configuration("PSP_PIX_KEY"));
        }

        let retirada = match charge.purpose() {
            ChargePurpose::Purchase { .. } => None,

            ChargePurpose::Withdrawal { amount_cents } => Some(Withdrawal::Saque(
                withdrawal_details(amount_cents, withdrawal_parameters, false)?,
            )),

            ChargePurpose::Change {
                withdrawal_cents, ..
            } => Some(Withdrawal::Troco(withdrawal_details(
                withdrawal_cents,
                withdrawal_parameters,
                true,
            )?)),
        };

        Ok(Self {
            calendario: Calendar {
                expiracao: expiration_seconds,
            },
            chave: pix_key.to_owned(),
            valor: ChargeValue {
                original: decimal_amount(charge.original_amount_cents())?,
                change_mode: 0,
                retirada,
            },
        })
    }
}

fn withdrawal_details(
    amount_cents: i64,
    parameters: Option<&WithdrawalParameters>,
    is_change: bool,
) -> Result<WithdrawalDetails, PspError> {
    let parameters = parameters.ok_or(PspError::Configuration("MERCHANT_CASH_ENROLLMENT"))?;

    if is_change && !parameters.agent_category.supports_change() {
        return Err(PspError::InvalidChargeRequest(
            "merchant agent category does not support Pix Troco",
        ));
    }

    Ok(WithdrawalDetails {
        valor: decimal_amount(amount_cents)?,
        change_mode: 0,
        agent_mode: parameters.agent_category.api_code(),
        facilitator_ispb: parameters.facilitator_ispb.clone(),
    })
}

fn decimal_amount(cents: i64) -> Result<String, PspError> {
    const MAX_AMOUNT_CENTS: i64 = 999_999_999_999;

    if !(0..=MAX_AMOUNT_CENTS).contains(&cents) {
        return Err(PspError::InvalidChargeRequest(
            "amount exceeds the API Pix supported range",
        ));
    }

    Ok(format!("{}.{:02}", cents / 100, cents % 100))
}

impl CobResponse {
    pub(super) fn validate(&self, expected_txid: &str) -> Result<(), PspError> {
        if self.txid != expected_txid
            || self.location.trim().is_empty()
            || self.pix_copia_e_cola.trim().is_empty()
            || !matches!(
                self.status.as_str(),
                "ATIVA" | "CONCLUIDA" | "REMOVIDA_PELO_USUARIO_RECEBEDOR" | "REMOVIDA_PELO_PSP"
            )
        {
            return Err(PspError::InvalidChargeResponse);
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn charge(purpose: ChargePurpose) -> Charge {
        Charge::new(
            "charge-1".to_owned(),
            "merchant-1".to_owned(),
            "operation-123".to_owned(),
            purpose,
        )
        .unwrap()
    }

    fn parameters(agent_mode: &str) -> WithdrawalParameters {
        let category = match agent_mode {
            "AGTEC" => "commercial_establishment",
            "AGFSS" => "facilitator",
            _ => panic!("unsupported test agent"),
        };
        WithdrawalParameters::new(category, "12345678").unwrap()
    }

    #[test]
    fn purchase_serialization_uses_api_pix_names_and_omits_withdrawal() {
        let charge = charge(ChargePurpose::Purchase { amount_cents: 1050 });
        let request = CreateCobRequest::from_charge(&charge, "test-key", 60, None).unwrap();

        assert_eq!(
            serde_json::to_value(request).unwrap(),
            json!({
                "calendario": {"expiracao": 60},
                "chave": "test-key",
                "valor": {"original": "10.50", "modalidadeAlteracao": 0}
            })
        );
    }

    #[test]
    fn withdrawal_serialization_has_zero_original_and_only_saque_group() {
        let charge = charge(ChargePurpose::Withdrawal { amount_cents: 5000 });
        let request =
            CreateCobRequest::from_charge(&charge, "test-key", 60, Some(&parameters("AGFSS")))
                .unwrap();

        assert_eq!(
            serde_json::to_value(request).unwrap(),
            json!({
                "calendario": {"expiracao": 60},
                "chave": "test-key",
                "valor": {
                    "original": "0.00",
                    "modalidadeAlteracao": 0,
                    "retirada": {"saque": {
                        "valor": "50.00",
                        "modalidadeAlteracao": 0,
                        "modalidadeAgente": "AGFSS",
                        "prestadorDoServicoDeSaque": "12345678"
                    }}
                }
            })
        );
    }

    #[test]
    fn change_serialization_keeps_purchase_and_cash_amounts_separate() {
        let charge = charge(ChargePurpose::Change {
            purchase_cents: 1050,
            withdrawal_cents: 500,
        });
        let request =
            CreateCobRequest::from_charge(&charge, "test-key", 60, Some(&parameters("AGTEC")))
                .unwrap();

        assert_eq!(
            serde_json::to_value(request).unwrap(),
            json!({
                "calendario": {"expiracao": 60},
                "chave": "test-key",
                "valor": {
                    "original": "10.50",
                    "modalidadeAlteracao": 0,
                    "retirada": {"troco": {
                        "valor": "5.00",
                        "modalidadeAlteracao": 0,
                        "modalidadeAgente": "AGTEC",
                        "prestadorDoServicoDeSaque": "12345678"
                    }}
                }
            })
        );
    }

    #[test]
    fn cash_operations_require_agent_configuration() {
        for purpose in [
            ChargePurpose::Withdrawal { amount_cents: 5000 },
            ChargePurpose::Change {
                purchase_cents: 1000,
                withdrawal_cents: 500,
            },
        ] {
            let result = CreateCobRequest::from_charge(&charge(purpose), "test-key", 60, None);

            assert!(matches!(
                result,
                Err(PspError::Configuration("MERCHANT_CASH_ENROLLMENT"))
            ));
        }
    }

    #[test]
    fn cash_categories_map_to_api_codes_and_restrict_change() {
        for (category, code, supports_change) in [
            ("commercial_establishment", "AGTEC", true),
            ("correspondent", "AGTOT", true),
            ("other_legal_entity", "AGTOT", false),
            ("facilitator", "AGFSS", false),
        ] {
            let parameters = WithdrawalParameters::new(category, "12345678").unwrap();
            let withdrawal = charge(ChargePurpose::Withdrawal { amount_cents: 5000 });
            let request =
                CreateCobRequest::from_charge(&withdrawal, "test-key", 60, Some(&parameters))
                    .unwrap();
            let json = serde_json::to_value(request).unwrap();
            assert_eq!(json["valor"]["retirada"]["saque"]["modalidadeAgente"], code);
            assert_eq!(
                json["valor"]["retirada"]["saque"]["prestadorDoServicoDeSaque"],
                "12345678"
            );

            let change = charge(ChargePurpose::Change {
                purchase_cents: 1000,
                withdrawal_cents: 500,
            });
            let result = CreateCobRequest::from_charge(&change, "test-key", 60, Some(&parameters));
            if supports_change {
                let json = serde_json::to_value(result.unwrap()).unwrap();
                assert_eq!(json["valor"]["retirada"]["troco"]["modalidadeAgente"], code);
            } else {
                assert!(matches!(result, Err(PspError::InvalidChargeRequest(_))));
            }
        }
    }

    #[test]
    fn invalid_categories_and_deprecated_wire_codes_cannot_configure_an_agent() {
        for category in ["", "unknown", "AGPSS", "AGTOT", "commercial_establishment "] {
            assert!(matches!(
                WithdrawalParameters::new(category, "12345678"),
                Err(PspError::Configuration("MERCHANT_CASH_AGENT_CATEGORY"))
            ));
        }
    }

    #[test]
    fn facilitator_ispb_must_follow_api_pix_format() {
        for ispb in [
            "",
            "1234567",
            "123456789",
            "1234567a",
            "1234567-",
            "1234567 ",
        ] {
            assert!(matches!(
                WithdrawalParameters::new("commercial_establishment", ispb),
                Err(PspError::Configuration("MERCHANT_CASH_FACILITATOR_ISPB"))
            ));
        }
        assert!(WithdrawalParameters::new("commercial_establishment", "12AB5678").is_ok());
    }

    #[test]
    fn expiration_and_pix_key_are_required() {
        let charge = charge(ChargePurpose::Purchase { amount_cents: 1000 });

        assert!(matches!(
            CreateCobRequest::from_charge(&charge, "test-key", 0, None),
            Err(PspError::InvalidChargeRequest(_))
        ));
        assert!(matches!(
            CreateCobRequest::from_charge(&charge, "  ", 60, None),
            Err(PspError::Configuration("PSP_PIX_KEY"))
        ));
    }

    #[test]
    fn money_formatting_is_exact_and_pads_decimal_places() {
        for (cents, expected) in [
            (0, "0.00"),
            (1, "0.01"),
            (10, "0.10"),
            (99, "0.99"),
            (100, "1.00"),
            (101, "1.01"),
            (1050, "10.50"),
            (999_999_999_999, "9999999999.99"),
        ] {
            assert_eq!(decimal_amount(cents).unwrap(), expected);
        }
    }

    #[test]
    fn values_outside_the_wire_format_range_are_rejected() {
        for cents in [-1, 1_000_000_000_000, i64::MAX] {
            assert!(matches!(
                decimal_amount(cents),
                Err(PspError::InvalidChargeRequest(_))
            ));
        }
        let charge = charge(ChargePurpose::Purchase {
            amount_cents: i64::MAX,
        });
        assert!(matches!(
            CreateCobRequest::from_charge(&charge, "test-key", 60, None),
            Err(PspError::InvalidChargeRequest(_))
        ));
    }

    fn response_document() -> serde_json::Value {
        json!({
            "txid": "0123456789abcdef0123456789abcdef",
            "status": "ATIVA",
            "location": "http://psp.local/qr/example",
            "pixCopiaECola": "test-copy-and-paste-code",
            "revisao": 0,
            "calendario": {"expiracao": 60}
        })
    }

    #[test]
    fn charge_response_reads_api_fields_and_ignores_extra_metadata() {
        let response: CobResponse = serde_json::from_value(response_document()).unwrap();

        response
            .validate("0123456789abcdef0123456789abcdef")
            .unwrap();
        assert_eq!(response.location, "http://psp.local/qr/example");
        assert_eq!(response.pix_copia_e_cola, "test-copy-and-paste-code");
    }

    #[test]
    fn charge_response_cannot_be_associated_with_a_different_txid() {
        let response: CobResponse = serde_json::from_value(response_document()).unwrap();

        assert!(matches!(
            response.validate("abcdef0123456789abcdef0123456789"),
            Err(PspError::InvalidChargeResponse)
        ));
    }

    #[test]
    fn charge_response_requires_usable_payment_data() {
        for field in ["location", "pixCopiaECola"] {
            for value in ["", " \t "] {
                let mut document = response_document();
                document[field] = json!(value);
                let response: CobResponse = serde_json::from_value(document).unwrap();

                assert!(matches!(
                    response.validate("0123456789abcdef0123456789abcdef"),
                    Err(PspError::InvalidChargeResponse)
                ));
            }
        }
    }

    #[test]
    fn charge_response_does_not_silently_accept_an_unknown_status() {
        let mut document = response_document();
        document["status"] = json!("UNRECOGNIZED_STATUS");
        let response: CobResponse = serde_json::from_value(document).unwrap();

        assert!(matches!(
            response.validate("0123456789abcdef0123456789abcdef"),
            Err(PspError::InvalidChargeResponse)
        ));
    }

    #[test]
    fn response_can_represent_a_charge_that_has_changed_since_creation() {
        for status in [
            "CONCLUIDA",
            "REMOVIDA_PELO_PSP",
            "REMOVIDA_PELO_USUARIO_RECEBEDOR",
        ] {
            let mut document = response_document();
            document["status"] = json!(status);
            let response: CobResponse = serde_json::from_value(document).unwrap();

            response
                .validate("0123456789abcdef0123456789abcdef")
                .unwrap();
        }
    }

    #[test]
    fn response_without_required_fields_is_rejected_during_deserialization() {
        for field in ["txid", "status", "location", "pixCopiaECola"] {
            let mut document = response_document();
            document.as_object_mut().unwrap().remove(field);

            assert!(serde_json::from_value::<CobResponse>(document).is_err());
        }
    }
}
