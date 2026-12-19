use mongodb::{Collection, Database};
use serde::Serialize;

use super::{
    Charge, ChargePurpose, IssuanceStatus,
    repository::{ChargeRepository, RepositoryError},
};

#[derive(Serialize)]
struct ChargeDocument {
    #[serde(rename = "_id")]
    id: String,
    merchant_id: String,
    external_id: String,
    purpose: PurposeDocument,
    issuance_status: IssuanceStatusDocument,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum PurposeDocument {
    Purchase {
        amount_cents: i64,
    },
    Withdrawal {
        amount_cents: i64,
    },
    Change {
        purchase_cents: i64,
        withdrawal_cents: i64,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum IssuanceStatusDocument {
    Pending,
}

impl From<ChargePurpose> for PurposeDocument {
    fn from(purpose: ChargePurpose) -> Self {
        match purpose {
            ChargePurpose::Purchase { amount_cents } => Self::Purchase { amount_cents },
            ChargePurpose::Withdrawal { amount_cents } => Self::Withdrawal { amount_cents },
            ChargePurpose::Change {
                purchase_cents,
                withdrawal_cents,
            } => Self::Change {
                purchase_cents,
                withdrawal_cents,
            },
        }
    }
}

impl From<IssuanceStatus> for IssuanceStatusDocument {
    fn from(status: IssuanceStatus) -> Self {
        match status {
            IssuanceStatus::Pending => Self::Pending,
        }
    }
}

impl From<&Charge> for ChargeDocument {
    fn from(charge: &Charge) -> Self {
        Self {
            id: charge.id().to_owned(),
            merchant_id: charge.merchant_id().to_owned(),
            external_id: charge.external_id().to_owned(),
            purpose: charge.purpose().into(),
            issuance_status: charge.issuance_status().into(),
        }
    }
}

pub(crate) struct MongoChargeRepository {
    collection: Collection<ChargeDocument>,
}

impl MongoChargeRepository {
    pub(crate) fn new(database: Database) -> Self {
        Self {
            collection: database.collection("charges"),
        }
    }
}

impl ChargeRepository for MongoChargeRepository {
    async fn insert(&self, charge: &Charge) -> Result<(), RepositoryError> {
        let document = ChargeDocument::from(charge);

        self.collection.insert_one(document).await?;

        Ok(())
    }
}
