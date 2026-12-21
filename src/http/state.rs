use std::sync::Arc;

use mongodb::Client;

use crate::charge::{ChargeService, MongoChargeRepository};
use crate::merchant::MongoMerchantRepository;

#[derive(Clone)]
pub(crate) struct AppState {
    pub(crate) mongo: Client,
    pub(crate) charges: Arc<ChargeService<MongoMerchantRepository, MongoChargeRepository>>,
}
