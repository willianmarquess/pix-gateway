use super::Merchant;

pub(crate) type RepositoryError = Box<dyn std::error::Error + Send + Sync>;

pub(crate) trait MerchantRepository {
    async fn find_by_id(&self, id: &str) -> Result<Option<Merchant>, RepositoryError>;
}
