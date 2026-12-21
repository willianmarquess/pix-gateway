use mongodb::{
    Collection, Database,
    bson::{doc, to_bson},
};
use serde::{Deserialize, Serialize};

use crate::charge::IssuanceData;

use super::{
    Charge, ChargePurpose, IssuanceStatus,
    repository::{ChargeRepository, ChargeSnapshot, RepositoryError, UpdateOutcome},
};

#[derive(Serialize, Deserialize)]
struct IssuanceDataDocument {
    psp_binding_id: String,
    txid: String,
    location: String,
    pix_copy_and_paste: String,
}

impl From<&IssuanceData> for IssuanceDataDocument {
    fn from(data: &IssuanceData) -> Self {
        Self {
            psp_binding_id: data.psp_binding_id.clone(),
            txid: data.txid.clone(),
            location: data.location.clone(),
            pix_copy_and_paste: data.pix_copy_and_paste.clone(),
        }
    }
}

impl From<IssuanceDataDocument> for IssuanceData {
    fn from(document: IssuanceDataDocument) -> Self {
        Self {
            psp_binding_id: document.psp_binding_id,
            txid: document.txid,
            location: document.location,
            pix_copy_and_paste: document.pix_copy_and_paste,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct ChargeDocument {
    #[serde(rename = "_id")]
    id: String,
    merchant_id: String,
    external_id: String,
    purpose: PurposeDocument,
    issuance_status: IssuanceStatusDocument,
    version: i64,
    #[serde(default)]
    issuance_data: Option<IssuanceDataDocument>,
}

#[derive(Serialize, Deserialize)]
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

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum IssuanceStatusDocument {
    Pending,
    Issued,
    Rejected,
    Unknown,
}

impl From<PurposeDocument> for ChargePurpose {
    fn from(purpose: PurposeDocument) -> Self {
        match purpose {
            PurposeDocument::Purchase { amount_cents } => Self::Purchase { amount_cents },
            PurposeDocument::Withdrawal { amount_cents } => Self::Withdrawal { amount_cents },
            PurposeDocument::Change {
                purchase_cents,
                withdrawal_cents,
            } => Self::Change {
                purchase_cents,
                withdrawal_cents,
            },
        }
    }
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

impl From<IssuanceStatusDocument> for IssuanceStatus {
    fn from(status: IssuanceStatusDocument) -> Self {
        match status {
            IssuanceStatusDocument::Pending => Self::Pending,
            IssuanceStatusDocument::Issued => Self::Issued,
            IssuanceStatusDocument::Rejected => Self::Rejected,
            IssuanceStatusDocument::Unknown => Self::Unknown,
        }
    }
}

impl From<IssuanceStatus> for IssuanceStatusDocument {
    fn from(status: IssuanceStatus) -> Self {
        match status {
            IssuanceStatus::Pending => Self::Pending,
            IssuanceStatus::Issued => Self::Issued,
            IssuanceStatus::Rejected => Self::Rejected,
            IssuanceStatus::Unknown => Self::Unknown,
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
            version: 0,
            issuance_data: charge.issuance_data().map(IssuanceDataDocument::from),
        }
    }
}

impl TryFrom<ChargeDocument> for ChargeSnapshot {
    type Error = RepositoryError;

    fn try_from(document: ChargeDocument) -> Result<Self, Self::Error> {
        if document.version < 0 {
            return Err(std::io::Error::other("invalid stored charge version").into());
        }

        let charge = Charge::restore(
            document.id,
            document.merchant_id,
            document.external_id,
            document.purpose.into(),
            document.issuance_status.into(),
            document.issuance_data.map(IssuanceData::from),
        )?;

        Ok(Self {
            charge,
            version: document.version,
        })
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

    async fn find_by_id(&self, id: &str) -> Result<Option<ChargeSnapshot>, RepositoryError> {
        let document = self.collection.find_one(doc! { "_id": id }).await?;

        document.map(ChargeSnapshot::try_from).transpose()
    }

    async fn update_issuance(
        &self,
        charge: &Charge,
        expected_version: i64,
    ) -> Result<UpdateOutcome, RepositoryError> {
        if expected_version < 0 {
            return Err(std::io::Error::other("invalid expected version").into());
        }

        let next_version = expected_version
            .checked_add(1)
            .ok_or_else(|| std::io::Error::other("charge version overflow"))?;

        let status = to_bson(&IssuanceStatusDocument::from(charge.issuance_status()))?;
        let issuance_data = to_bson(&charge.issuance_data().map(IssuanceDataDocument::from))?;

        let result = self
            .collection
            .update_one(
                doc! {
                    "_id": charge.id(),
                    "version": expected_version,
                },
                doc! {
                    "$set": {
                        "issuance_status": status,
                        "issuance_data": issuance_data,
                        "version": next_version,
                    }
                },
            )
            .await?;

        if result.matched_count == 0 {
            return Ok(UpdateOutcome::Conflict);
        }

        Ok(UpdateOutcome::Updated {
            version: next_version,
        })
    }
}

#[cfg(test)]
mod tests {
    use mongodb::bson::{Document, from_document, to_document};

    use super::*;
    use crate::charge::model::{ChargeError, IssuanceObservation, TransitionOutcome};

    fn stored_document() -> Document {
        doc! {
            "_id": "charge-1",
            "merchant_id": "merchant-1",
            "external_id": "operation-123",
            "purpose": {
                "type": "purchase",
                "amount_cents": 1050_i64,
            },
            "issuance_status": "issued",
            "version": 7_i64,
        }
    }

    #[test]
    fn insertion_document_uses_external_id_integer_cents_and_initial_version() {
        let charge = Charge::new(
            "charge-1".to_owned(),
            "merchant-1".to_owned(),
            "operation-123".to_owned(),
            ChargePurpose::Change {
                purchase_cents: 1000,
                withdrawal_cents: 500,
            },
        )
        .unwrap();

        let document = to_document(&ChargeDocument::from(&charge)).unwrap();

        assert_eq!(
            document,
            doc! {
                "_id": "charge-1",
                "merchant_id": "merchant-1",
                "external_id": "operation-123",
                "purpose": {
                    "type": "change",
                    "purchase_cents": 1000_i64,
                    "withdrawal_cents": 500_i64,
                },
                "issuance_status": "pending",
                "issuance_data": mongodb::bson::Bson::Null,
                "version": 0_i64,
            }
        );
    }

    #[test]
    fn stored_status_and_version_are_restored_without_resetting_to_pending() {
        for (stored_status, expected_status) in [
            ("pending", IssuanceStatus::Pending),
            ("issued", IssuanceStatus::Issued),
            ("rejected", IssuanceStatus::Rejected),
            ("unknown", IssuanceStatus::Unknown),
        ] {
            let mut document = stored_document();
            document.insert("issuance_status", stored_status);
            let document: ChargeDocument = from_document(document).unwrap();

            let snapshot = ChargeSnapshot::try_from(document).unwrap();

            assert_eq!(snapshot.version, 7);
            assert_eq!(snapshot.charge.issuance_status(), expected_status);
            assert_eq!(snapshot.charge.id(), "charge-1");
            assert_eq!(snapshot.charge.merchant_id(), "merchant-1");
            assert_eq!(snapshot.charge.external_id(), "operation-123");
            assert_eq!(snapshot.charge.total_amount_cents(), 1050);
        }
    }

    #[test]
    fn stored_withdrawal_preserves_zero_original_amount() {
        let mut document = stored_document();
        document.insert(
            "purpose",
            doc! {
                "type": "withdrawal",
                "amount_cents": 5000_i64,
            },
        );
        let document: ChargeDocument = from_document(document).unwrap();

        let snapshot = ChargeSnapshot::try_from(document).unwrap();

        assert_eq!(snapshot.charge.original_amount_cents(), 0);
        assert_eq!(snapshot.charge.withdrawal_amount_cents(), 5000);
        assert_eq!(snapshot.charge.total_amount_cents(), 5000);
    }

    #[test]
    fn restored_confirmation_cannot_be_overwritten_by_late_uncertainty() {
        let document: ChargeDocument = from_document(stored_document()).unwrap();
        let mut snapshot = ChargeSnapshot::try_from(document).unwrap();

        let outcome = snapshot
            .charge
            .apply_issuance(IssuanceObservation::Uncertain)
            .unwrap();

        assert_eq!(outcome, TransitionOutcome::Unchanged);
        assert_eq!(snapshot.charge.issuance_status(), IssuanceStatus::Issued);
        assert_eq!(snapshot.version, 7);
    }

    #[test]
    fn invalid_stored_amount_is_rejected_by_domain_validation() {
        let mut document = stored_document();
        document.insert(
            "purpose",
            doc! {
                "type": "purchase",
                "amount_cents": 0_i64,
            },
        );
        let document: ChargeDocument = from_document(document).unwrap();

        let error = ChargeSnapshot::try_from(document).unwrap_err();

        assert!(matches!(
            error.downcast_ref::<ChargeError>(),
            Some(ChargeError::InvalidPurchaseAmount)
        ));
    }

    #[test]
    fn negative_stored_version_is_rejected() {
        let mut document = stored_document();
        document.insert("version", -1_i64);
        let document: ChargeDocument = from_document(document).unwrap();

        let error = ChargeSnapshot::try_from(document).unwrap_err();

        assert_eq!(error.to_string(), "invalid stored charge version");
    }

    #[test]
    fn unknown_stored_status_is_not_silently_treated_as_pending() {
        let mut document = stored_document();
        document.insert("issuance_status", "unrecognized_status");

        assert!(from_document::<ChargeDocument>(document).is_err());
    }

    #[test]
    fn document_without_version_requires_migration() {
        let mut document = stored_document();
        document.remove("version");

        assert!(from_document::<ChargeDocument>(document).is_err());
    }

    #[test]
    fn stored_issuance_data_survives_restoration_and_serialization() {
        let data = doc! {
            "psp_binding_id": "0001",
            "txid": "0123456789abcdef0123456789abcdef",
            "location": "https://psp.invalid/qr/example",
            "pix_copy_and_paste": "test-payment-code",
        };
        let mut document = stored_document();
        document.insert("issuance_data", data.clone());
        let document: ChargeDocument = from_document(document).unwrap();
        let snapshot = ChargeSnapshot::try_from(document).unwrap();

        let restored = snapshot.charge.issuance_data().unwrap();
        assert_eq!(restored.psp_binding_id, "0001");
        assert_eq!(restored.txid, "0123456789abcdef0123456789abcdef");
        assert_eq!(restored.location, "https://psp.invalid/qr/example");
        assert_eq!(restored.pix_copy_and_paste, "test-payment-code");
        assert_eq!(snapshot.charge.issuance_status(), IssuanceStatus::Issued);
        assert_eq!(snapshot.version, 7);

        let serialized = to_document(&ChargeDocument::from(&snapshot.charge)).unwrap();
        assert_eq!(serialized.get_document("issuance_data").unwrap(), &data);
    }

    #[test]
    fn absent_or_null_issuance_data_restores_as_none() {
        for explicit_null in [false, true] {
            let mut document = stored_document();
            if explicit_null {
                document.insert("issuance_data", mongodb::bson::Bson::Null);
            }
            let document: ChargeDocument = from_document(document).unwrap();
            let snapshot = ChargeSnapshot::try_from(document).unwrap();
            assert!(snapshot.charge.issuance_data().is_none());
        }
    }

    #[test]
    fn incomplete_stored_issuance_data_is_rejected() {
        let mut document = stored_document();
        document.insert("issuance_data", doc! { "psp_binding_id": "0001" });
        assert!(from_document::<ChargeDocument>(document).is_err());
    }
}
