mod model;
mod mongo;
mod repository;
mod service;

pub(crate) use model::{Capability, Merchant, MerchantStatus};
pub(crate) use mongo::MongoMerchantRepository;
pub(crate) use repository::MerchantRepository;
pub(crate) use repository::RepositoryError as MerchantRepositoryError;
pub(crate) use service::{AuthorizationError, MerchantService};
