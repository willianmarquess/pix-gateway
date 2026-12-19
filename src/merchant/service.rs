use super::{
    Capability, Merchant,
    model::TransactionDenied,
    repository::{MerchantRepository, RepositoryError},
};

#[derive(Debug, thiserror::Error)]
pub(crate) enum AuthorizationError {
    #[error("merchant not found")]
    NotFound,

    #[error("merchant authorization denied: {0}")]
    Denied(#[from] TransactionDenied),

    #[error("failed to load merchant")]
    Repository(#[source] RepositoryError),
}

pub(crate) struct MerchantService<R> {
    repository: R,
}

impl<R: MerchantRepository> MerchantService<R> {
    pub(crate) fn new(repository: R) -> Self {
        Self { repository }
    }

    pub(crate) async fn authorize_transaction(
        &self,
        merchant_id: &str,
        capability: Capability,
    ) -> Result<Merchant, AuthorizationError> {
        let merchant = self
            .repository
            .find_by_id(merchant_id)
            .await
            .map_err(AuthorizationError::Repository)?
            .ok_or(AuthorizationError::NotFound)?;
        merchant.ensure_can_transact(capability)?;

        Ok(merchant)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::merchant::MerchantStatus;

    struct StubRepository {
        lookup: fn(&str) -> Result<Option<Merchant>, RepositoryError>,
    }

    impl MerchantRepository for StubRepository {
        async fn find_by_id(&self, id: &str) -> Result<Option<Merchant>, RepositoryError> {
            (self.lookup)(id)
        }
    }

    #[tokio::test]
    async fn returns_not_found_when_merchant_does_not_exist() {
        let repository = StubRepository {
            lookup: |_| Ok(None),
        };

        let service = MerchantService::new(repository);

        let result = service
            .authorize_transaction("merchant-1", Capability::ImmediateCharge)
            .await;

        assert!(matches!(result, Err(AuthorizationError::NotFound)));
    }

    #[tokio::test]
    async fn preserves_repository_failure() {
        let repository = StubRepository {
            lookup: |_| Err(std::io::Error::other("database unavailable").into()),
        };

        let service = MerchantService::new(repository);

        let result = service
            .authorize_transaction("merchant-1", Capability::ImmediateCharge)
            .await;

        match result {
            Err(AuthorizationError::Repository(source)) => {
                assert_eq!(source.to_string(), "database unavailable");
            }
            other => panic!("Expected repository failure, got {other:?}"),
        }
    }

    #[tokio::test]
    async fn returns_authorized_merchant() {
        let repository = StubRepository {
            lookup: |id| {
                assert_eq!(id, "merchant-1");

                Ok(Some(Merchant::new(
                    id.to_owned(),
                    MerchantStatus::Active,
                    vec![Capability::ImmediateCharge],
                )))
            },
        };

        let service = MerchantService::new(repository);

        let merchant = service
            .authorize_transaction("merchant-1", Capability::ImmediateCharge)
            .await
            .expect("Merchant should be authorized");

        assert_eq!(merchant.id(), "merchant-1");
    }

    #[tokio::test]
    async fn returns_denied_when_merchant_is_inactive() {
        let repository = StubRepository {
            lookup: |id| {
                Ok(Some(Merchant::new(
                    id.to_owned(),
                    MerchantStatus::Inactive,
                    vec![Capability::ImmediateCharge],
                )))
            },
        };

        let service = MerchantService::new(repository);

        let result = service
            .authorize_transaction("merchant-1", Capability::ImmediateCharge)
            .await;

        assert!(matches!(
            result,
            Err(AuthorizationError::Denied(TransactionDenied::Inactive))
        ));
    }
}
