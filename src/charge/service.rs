use uuid::Uuid;

use crate::{
    charge::{
        model::{IssuanceObservation, IssuanceTransitionError, TransitionOutcome},
        repository::{ChargeSnapshot, UpdateOutcome},
    },
    merchant::{AuthorizationError, Capability, MerchantRepository, MerchantService},
};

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

const MAX_UPDATE_ATTEMPTS: usize = 3;

#[derive(Debug, thiserror::Error)]
pub(crate) enum UpdateChargeError {
    #[error("charge not found")]
    NotFound,

    #[error("invalid issuance transition: {0}")]
    InvalidTransition(#[from] IssuanceTransitionError),

    #[error("charge repository operation failed")]
    Repository(#[source] RepositoryError),

    #[error("charge update exceeded the concurrency retry limit")]
    ConflictLimitExceeded,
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

    pub(crate) async fn apply_issuance(
        &self,
        charge_id: &str,
        observation: IssuanceObservation,
    ) -> Result<ChargeSnapshot, UpdateChargeError> {
        for _ in 0..MAX_UPDATE_ATTEMPTS {
            let mut snapshot = self
                .repository
                .find_by_id(charge_id)
                .await
                .map_err(UpdateChargeError::Repository)?
                .ok_or(UpdateChargeError::NotFound)?;

            let outcome = snapshot.charge.apply_issuance(observation)?;

            if outcome == TransitionOutcome::Unchanged {
                return Ok(snapshot);
            }

            let update = self
                .repository
                .update_issuance(&snapshot.charge, snapshot.version)
                .await
                .map_err(UpdateChargeError::Repository)?;

            match update {
                UpdateOutcome::Updated { version } => {
                    snapshot.version = version;

                    return Ok(snapshot);
                }
                UpdateOutcome::Conflict => continue,
            }
        }

        Err(UpdateChargeError::ConflictLimitExceeded)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::{collections::VecDeque, sync::Mutex};

    use super::*;
    use crate::charge::IssuanceStatus;
    use crate::charge::repository::{ChargeSnapshot, UpdateOutcome};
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

        async fn find_by_id(&self, _id: &str) -> Result<Option<ChargeSnapshot>, RepositoryError> {
            panic!("Creation must not query an existing charge in these tests");
        }

        async fn update_issuance(
            &self,
            _charge: &Charge,
            _expected_version: i64,
        ) -> Result<UpdateOutcome, RepositoryError> {
            panic!("Creation must not update issuance in these tests");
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

        match result {
            Err(CreateChargeError::Repository(source)) => {
                assert_eq!(source.to_string(), "write failed");
            }
            other => panic!("Expected persistence failure, got {other:?}"),
        }

        assert_eq!(service.repository.insert_calls.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn invalid_charge_is_not_persisted() {
        let service = service(vec![Capability::ImmediateCharge], false);

        let result = service
            .create_pending(command(ChargePurpose::Purchase { amount_cents: 0 }))
            .await;

        assert!(matches!(
            result,
            Err(CreateChargeError::InvalidCharge(
                ChargeError::InvalidPurchaseAmount
            ))
        ));
        assert_eq!(service.repository.insert_calls.load(Ordering::Relaxed), 0);
    }

    struct NoMerchantAccess;

    impl MerchantRepository for NoMerchantAccess {
        async fn find_by_id(&self, _id: &str) -> Result<Option<Merchant>, MerchantRepositoryError> {
            panic!("Applying a PSP observation must not reauthorize the merchant");
        }
    }

    type ReadResult = Result<Option<ChargeSnapshot>, &'static str>;
    type WriteResult = Result<UpdateOutcome, &'static str>;

    struct ScriptedUpdateRepository {
        reads: Mutex<VecDeque<ReadResult>>,
        writes: Mutex<VecDeque<WriteResult>>,
        read_calls: AtomicUsize,
        updates: Mutex<Vec<(i64, IssuanceStatus)>>,
    }

    impl ChargeRepository for ScriptedUpdateRepository {
        async fn insert(&self, _charge: &Charge) -> Result<(), RepositoryError> {
            panic!("Updating issuance must not insert another charge");
        }

        async fn find_by_id(&self, id: &str) -> Result<Option<ChargeSnapshot>, RepositoryError> {
            assert_eq!(id, "charge-1");
            self.read_calls.fetch_add(1, Ordering::Relaxed);
            self.reads
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected additional read")
                .map_err(|message| std::io::Error::other(message).into())
        }

        async fn update_issuance(
            &self,
            charge: &Charge,
            expected_version: i64,
        ) -> Result<UpdateOutcome, RepositoryError> {
            assert_eq!(charge.id(), "charge-1");
            self.updates
                .lock()
                .unwrap()
                .push((expected_version, charge.issuance_status()));
            self.writes
                .lock()
                .unwrap()
                .pop_front()
                .expect("Unexpected additional write")
                .map_err(|message| std::io::Error::other(message).into())
        }
    }

    fn stored_charge(status: IssuanceStatus, version: i64) -> ReadResult {
        Ok(Some(ChargeSnapshot {
            charge: Charge::restore(
                "charge-1".to_owned(),
                "merchant-1".to_owned(),
                "operation-123".to_owned(),
                ChargePurpose::Purchase { amount_cents: 1050 },
                status,
                None,
            )
            .unwrap(),
            version,
        }))
    }

    fn update_service(
        reads: Vec<ReadResult>,
        writes: Vec<WriteResult>,
    ) -> ChargeService<NoMerchantAccess, ScriptedUpdateRepository> {
        ChargeService::new(
            MerchantService::new(NoMerchantAccess),
            ScriptedUpdateRepository {
                reads: Mutex::new(reads.into()),
                writes: Mutex::new(writes.into()),
                read_calls: AtomicUsize::new(0),
                updates: Mutex::new(Vec::new()),
            },
        )
    }

    #[tokio::test]
    async fn issuance_update_uses_loaded_version_and_preserves_charge_data() {
        let service = update_service(
            vec![stored_charge(IssuanceStatus::Pending, 4)],
            vec![Ok(UpdateOutcome::Updated { version: 5 })],
        );

        let snapshot = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await
            .unwrap();

        assert_eq!(snapshot.version, 5);
        assert_eq!(snapshot.charge.issuance_status(), IssuanceStatus::Issued);
        assert_eq!(snapshot.charge.merchant_id(), "merchant-1");
        assert_eq!(snapshot.charge.external_id(), "operation-123");
        assert_eq!(snapshot.charge.total_amount_cents(), 1050);
        assert_eq!(
            *service.repository.updates.lock().unwrap(),
            vec![(4, IssuanceStatus::Issued)],
        );
    }

    #[tokio::test]
    async fn repeated_or_late_observation_does_not_write_or_increment_version() {
        for observation in [
            IssuanceObservation::Confirmed,
            IssuanceObservation::Uncertain,
        ] {
            let service = update_service(vec![stored_charge(IssuanceStatus::Issued, 7)], vec![]);

            let snapshot = service
                .apply_issuance("charge-1", observation)
                .await
                .unwrap();

            assert_eq!(snapshot.version, 7);
            assert_eq!(snapshot.charge.issuance_status(), IssuanceStatus::Issued);
            assert!(service.repository.updates.lock().unwrap().is_empty());
        }
    }

    #[tokio::test]
    async fn contradictory_observation_is_not_persisted() {
        let service = update_service(vec![stored_charge(IssuanceStatus::Issued, 2)], vec![]);

        let result = service
            .apply_issuance("charge-1", IssuanceObservation::Rejected)
            .await;

        assert!(matches!(
            result,
            Err(UpdateChargeError::InvalidTransition(_))
        ));
        assert!(service.repository.updates.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn conflict_reloads_and_recognizes_observation_already_applied() {
        let service = update_service(
            vec![
                stored_charge(IssuanceStatus::Pending, 2),
                stored_charge(IssuanceStatus::Issued, 3),
            ],
            vec![Ok(UpdateOutcome::Conflict)],
        );

        let snapshot = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await
            .unwrap();

        assert_eq!(snapshot.version, 3);
        assert_eq!(snapshot.charge.issuance_status(), IssuanceStatus::Issued);
        assert_eq!(service.repository.read_calls.load(Ordering::Relaxed), 2);
        assert_eq!(service.repository.updates.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn conflict_reapplies_observation_using_the_new_version() {
        let service = update_service(
            vec![
                stored_charge(IssuanceStatus::Pending, 2),
                stored_charge(IssuanceStatus::Unknown, 3),
            ],
            vec![
                Ok(UpdateOutcome::Conflict),
                Ok(UpdateOutcome::Updated { version: 4 }),
            ],
        );

        let snapshot = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await
            .unwrap();

        assert_eq!(snapshot.version, 4);
        assert_eq!(snapshot.charge.issuance_status(), IssuanceStatus::Issued);
        assert_eq!(
            *service.repository.updates.lock().unwrap(),
            vec![(2, IssuanceStatus::Issued), (3, IssuanceStatus::Issued)],
        );
    }

    #[tokio::test]
    async fn reloading_after_conflict_can_reveal_an_invalid_transition() {
        let service = update_service(
            vec![
                stored_charge(IssuanceStatus::Pending, 2),
                stored_charge(IssuanceStatus::Rejected, 3),
            ],
            vec![Ok(UpdateOutcome::Conflict)],
        );

        let result = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await;

        assert!(matches!(
            result,
            Err(UpdateChargeError::InvalidTransition(_))
        ));
        assert_eq!(service.repository.updates.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn persistent_conflicts_stop_after_three_update_attempts() {
        let service = update_service(
            (0..3)
                .map(|version| stored_charge(IssuanceStatus::Pending, version))
                .collect(),
            (0..3).map(|_| Ok(UpdateOutcome::Conflict)).collect(),
        );

        let result = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await;

        assert!(matches!(
            result,
            Err(UpdateChargeError::ConflictLimitExceeded)
        ));
        assert_eq!(service.repository.read_calls.load(Ordering::Relaxed), 3);
        assert_eq!(service.repository.updates.lock().unwrap().len(), 3);
    }

    #[tokio::test]
    async fn missing_charge_is_not_inserted_or_updated() {
        let service = update_service(vec![Ok(None)], vec![]);

        let result = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await;

        assert!(matches!(result, Err(UpdateChargeError::NotFound)));
        assert!(service.repository.updates.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn read_failure_is_preserved_without_automatic_retry() {
        let service = update_service(vec![Err("read failed")], vec![]);

        let result = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await;

        match result {
            Err(UpdateChargeError::Repository(source)) => {
                assert_eq!(source.to_string(), "read failed")
            }
            other => panic!("Expected read failure, got {other:?}"),
        }
        assert_eq!(service.repository.read_calls.load(Ordering::Relaxed), 1);
        assert!(service.repository.updates.lock().unwrap().is_empty());
    }

    #[tokio::test]
    async fn write_failure_is_not_retried_as_a_known_version_conflict() {
        let service = update_service(
            vec![stored_charge(IssuanceStatus::Pending, 2)],
            vec![Err("write failed")],
        );

        let result = service
            .apply_issuance("charge-1", IssuanceObservation::Confirmed)
            .await;

        match result {
            Err(UpdateChargeError::Repository(source)) => {
                assert_eq!(source.to_string(), "write failed")
            }
            other => panic!("Expected write failure, got {other:?}"),
        }
        assert_eq!(service.repository.read_calls.load(Ordering::Relaxed), 1);
        assert_eq!(service.repository.updates.lock().unwrap().len(), 1);
    }
}
