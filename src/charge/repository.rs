use super::Charge;

pub(crate) type RepositoryError = Box<dyn std::error::Error + Send + Sync>;

pub(crate) trait ChargeRepository {
    async fn insert(&self, charge: &Charge) -> Result<(), RepositoryError>;
}
