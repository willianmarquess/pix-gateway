use mongodb::{Collection, Database, bson::doc};
use serde::Deserialize;

use super::{
    Capability, Merchant, MerchantStatus,
    repository::{MerchantRepository, RepositoryError},
};

#[derive(Deserialize)]
struct MerchantDocument {
    #[serde(rename = "_id")]
    id: String,
    status: MerchantStatus,
    capabilities: Vec<Capability>,
}

pub(crate) struct MongoMerchantRepository {
    collection: Collection<MerchantDocument>,
}

impl MongoMerchantRepository {
    pub(crate) fn new(database: Database) -> Self {
        Self {
            collection: database.collection("merchants"),
        }
    }
}

impl MerchantRepository for MongoMerchantRepository {
    async fn find_by_id(&self, id: &str) -> Result<Option<Merchant>, RepositoryError> {
        let document = self.collection.find_one(doc! { "_id": id }).await?;
        Ok(document
            .map(|document| Merchant::new(document.id, document.status, document.capabilities)))
    }
}
