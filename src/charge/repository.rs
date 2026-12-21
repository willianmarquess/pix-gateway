use super::Charge;

pub(crate) type RepositoryError = Box<dyn std::error::Error + Send + Sync>;

#[derive(Debug)]
pub(crate) struct ChargeSnapshot {
    pub(crate) charge: Charge,
    pub(crate) version: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum UpdateOutcome {
    Updated { version: i64 },
    Conflict,
}

pub(crate) trait ChargeRepository {
    async fn insert(&self, charge: &Charge) -> Result<(), RepositoryError>;

    async fn find_by_id(&self, id: &str) -> Result<Option<ChargeSnapshot>, RepositoryError>;

    async fn update_issuance(
        &self,
        charge: &Charge,
        expected_version: i64,
    ) -> Result<UpdateOutcome, RepositoryError>;
}
