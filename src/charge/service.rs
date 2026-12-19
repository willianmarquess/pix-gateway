use uuid::Uuid;

use crate::merchant::{AuthorizationError, Capability, MerchantRepository, MerchantService};

use super::{
    Charge, ChargeError, ChargePurpose,
    repository::{ChargeRepository, RepositoryError},
};

pub(crate) struct CreateCharge {
    pub(crate) merchant_id: String,
    pub(crate) external_id: String,
    pub(crate) purpose: ChargePurpose,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum CreateChargeError {
    #[error("invalid charge: {0}")]
    InvalidCharge(#[from] ChargeError),

    #[error("merchant authorization failed: {0}")]
    Authorization(#[from] AuthorizationError),

    #[error("failed to persist charge")]
    Repository(#[source] RepositoryError),
}

pub(crate) struct ChargeService<M, R> {
    merchants: MerchantService<M>,
    repository: R,
}

impl<M: MerchantRepository, R: ChargeRepository> ChargeService<M, R> {
    pub(crate) fn new(merchants: MerchantService<M>, repository: R) -> Self {
        Self {
            merchants,
            repository,
        }
    }

    pub(crate) async fn create_pending(
        &self,
        command: CreateCharge,
    ) -> Result<Charge, CreateChargeError> {
        let capability = match command.purpose {
            ChargePurpose::Purchase { .. } => Capability::ImmediateCharge,
            ChargePurpose::Withdrawal { .. } => Capability::Withdrawal,
            ChargePurpose::Change { .. } => Capability::Change,
        };

        let charge = Charge::new(
            Uuid::new_v4().to_string(),
            command.merchant_id,
            command.external_id,
            command.purpose,
        )?;

        self.merchants
            .authorize_transaction(charge.merchant_id(), capability)
            .await?;

        self.repository
            .insert(&charge)
            .await
            .map_err(CreateChargeError::Repository)?;

        Ok(charge)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;
    use crate::charge::IssuanceStatus;
    use crate::merchant::{Merchant, MerchantRepositoryError, MerchantStatus};

    struct StubMerchantRepository {
        capabilities: Vec<Capability>,
    }

    impl MerchantRepository for StubMerchantRepository {
        async fn find_by_id(&self, id: &str) -> Result<Option<Merchant>, MerchantRepositoryError> {
            Ok(Some(Merchant::new(
                id.to_owned(),
                MerchantStatus::Active,
                self.capabilities.clone(),
            )))
        }
    }

    #[derive(Default)]
    struct StubChargeRepository {
        insert_calls: AtomicUsize,
        fail: bool,
    }

    impl ChargeRepository for StubChargeRepository {
        async fn insert(&self, _charge: &Charge) -> Result<(), RepositoryError> {
            self.insert_calls.fetch_add(1, Ordering::Relaxed);

            if self.fail {
                return Err(std::io::Error::other("write failed").into());
            }

            Ok(())
        }
    }

    fn service(
        capabilities: Vec<Capability>,
        fail_insert: bool,
    ) -> ChargeService<StubMerchantRepository, StubChargeRepository> {
        let merchants = MerchantService::new(StubMerchantRepository { capabilities });

        let repository = StubChargeRepository {
            fail: fail_insert,
            ..Default::default()
        };

        ChargeService::new(merchants, repository)
    }

    fn command(purpose: ChargePurpose) -> CreateCharge {
        CreateCharge {
            merchant_id: "merchant-1".to_owned(),
            external_id: "operation-123".to_owned(),
            purpose,
        }
    }

    #[tokio::test]
    async fn creates_pending_charge_for_each_authorized_purpose() {
        let cases = [
            (
                ChargePurpose::Purchase { amount_cents: 1000 },
                Capability::ImmediateCharge,
            ),
            (
                ChargePurpose::Withdrawal { amount_cents: 1000 },
                Capability::Withdrawal,
            ),
            (
                ChargePurpose::Change {
                    purchase_cents: 1000,
                    withdrawal_cents: 500,
                },
                Capability::Change,
            ),
        ];

        for (purpose, capability) in cases {
            let service = service(vec![capability], false);

            let charge = service
                .create_pending(command(purpose))
                .await
                .expect("Charge should be created");

            assert_eq!(charge.merchant_id(), "merchant-1");
            assert_eq!(charge.external_id(), "operation-123");
            assert_eq!(charge.purpose(), purpose);
            assert_eq!(charge.issuance_status(), IssuanceStatus::Pending);
            assert!(Uuid::parse_str(charge.id()).is_ok());

            assert_eq!(service.repository.insert_calls.load(Ordering::Relaxed), 1);
        }
    }

    #[tokio::test]
    async fn does_not_insert_when_authorization_is_denied() {
        let service = service(vec![], false);

        let result = service
            .create_pending(command(ChargePurpose::Purchase { amount_cents: 1000 }))
            .await;

        assert!(matches!(
            result,
            Err(CreateChargeError::Authorization(
                AuthorizationError::Denied(_)
            ))
        ));

        assert_eq!(service.repository.insert_calls.load(Ordering::Relaxed), 0);
    }

    #[tokio::test]
    async fn returns_error_when_persistence_fails() {
        let service = service(vec![Capability::ImmediateCharge], true);

        let result = service
            .create_pending(command(ChargePurpose::Purchase { amount_cents: 1000 }))
            .await;

        assert!(matches!(result, Err(CreateChargeError::Repository(_))));

        assert_eq!(service.repository.insert_calls.load(Ordering::Relaxed), 1);
    }
}
