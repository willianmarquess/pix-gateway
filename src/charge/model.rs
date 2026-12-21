#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IssuanceStatus {
    Pending,
    Issued,
    Rejected,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct IssuanceData {
    pub(crate) psp_binding_id: String,
    pub(crate) txid: String,
    pub(crate) location: String,
    pub(crate) pix_copy_and_paste: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IssuanceObservation {
    Confirmed,
    Rejected,
    Uncertain,
}

#[derive(Debug, thiserror::Error)]
#[error("invalid issuance transition from {current:?} using {observation:?}")]
pub(crate) struct IssuanceTransitionError {
    pub(crate) current: IssuanceStatus,
    pub(crate) observation: IssuanceObservation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TransitionOutcome {
    Applied,
    Unchanged,
}

const ISSUANCE_TRANSITIONS: &[(IssuanceStatus, IssuanceObservation, IssuanceStatus)] = {
    use IssuanceObservation as O;
    use IssuanceStatus as S;

    &[
        (S::Pending, O::Confirmed, S::Issued),
        (S::Pending, O::Rejected, S::Rejected),
        (S::Pending, O::Uncertain, S::Unknown),
        (S::Unknown, O::Confirmed, S::Issued),
        (S::Unknown, O::Rejected, S::Rejected),
        (S::Unknown, O::Uncertain, S::Unknown),
        (S::Issued, O::Confirmed, S::Issued),
        (S::Issued, O::Uncertain, S::Issued),
        (S::Rejected, O::Rejected, S::Rejected),
        (S::Rejected, O::Uncertain, S::Rejected),
    ]
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ChargePurpose {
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

#[derive(Debug, thiserror::Error)]
pub(crate) enum ChargeError {
    #[error("purchase amount must be greater than zero")]
    InvalidPurchaseAmount,

    #[error("withdrawal amount must be greater than zero")]
    InvalidWithdrawalAmount,

    #[error("total amount exceeds the supported range")]
    AmountOverflow,
}

impl ChargePurpose {
    fn validate(&self) -> Result<(), ChargeError> {
        match *self {
            Self::Purchase { amount_cents } => {
                if amount_cents <= 0 {
                    return Err(ChargeError::InvalidPurchaseAmount);
                }
            }
            Self::Withdrawal { amount_cents } => {
                if amount_cents <= 0 {
                    return Err(ChargeError::InvalidWithdrawalAmount);
                }
            }
            Self::Change {
                purchase_cents,
                withdrawal_cents,
            } => {
                if purchase_cents <= 0 {
                    return Err(ChargeError::InvalidPurchaseAmount);
                }

                if withdrawal_cents <= 0 {
                    return Err(ChargeError::InvalidWithdrawalAmount);
                }

                purchase_cents
                    .checked_add(withdrawal_cents)
                    .ok_or(ChargeError::AmountOverflow)?;
            }
        }

        Ok(())
    }

    fn original_amount_cents(&self) -> i64 {
        match *self {
            Self::Purchase { amount_cents } => amount_cents,
            Self::Withdrawal { .. } => 0,
            Self::Change { purchase_cents, .. } => purchase_cents,
        }
    }

    fn withdrawal_amount_cents(&self) -> i64 {
        match *self {
            Self::Purchase { .. } => 0,
            Self::Withdrawal { amount_cents } => amount_cents,
            Self::Change {
                withdrawal_cents, ..
            } => withdrawal_cents,
        }
    }
}

#[derive(Debug)]
pub(crate) struct Charge {
    id: String,
    merchant_id: String,
    external_id: String,
    purpose: ChargePurpose,
    issuance_status: IssuanceStatus,
    issuance_data: Option<IssuanceData>,
}

impl Charge {
    pub(crate) fn new(
        id: String,
        merchant_id: String,
        external_id: String,
        purpose: ChargePurpose,
    ) -> Result<Self, ChargeError> {
        purpose.validate()?;

        Ok(Self {
            id,
            merchant_id,
            external_id,
            purpose,
            issuance_status: IssuanceStatus::Pending,
            issuance_data: None,
        })
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn merchant_id(&self) -> &str {
        &self.merchant_id
    }

    pub(crate) fn external_id(&self) -> &str {
        &self.external_id
    }

    pub(crate) fn purpose(&self) -> ChargePurpose {
        self.purpose
    }

    pub(crate) fn original_amount_cents(&self) -> i64 {
        self.purpose.original_amount_cents()
    }

    pub(crate) fn withdrawal_amount_cents(&self) -> i64 {
        self.purpose.withdrawal_amount_cents()
    }

    pub(crate) fn total_amount_cents(&self) -> i64 {
        self.original_amount_cents() + self.withdrawal_amount_cents()
    }

    pub(crate) fn issuance_status(&self) -> IssuanceStatus {
        self.issuance_status
    }

    pub(crate) fn apply_issuance(
        &mut self,
        observation: IssuanceObservation,
    ) -> Result<TransitionOutcome, IssuanceTransitionError> {
        let next_status = ISSUANCE_TRANSITIONS
            .iter()
            .find_map(|&(current, received, next)| {
                (current == self.issuance_status && received == observation).then_some(next)
            })
            .ok_or(IssuanceTransitionError {
                current: self.issuance_status,
                observation,
            })?;

        if next_status == self.issuance_status {
            return Ok(TransitionOutcome::Unchanged);
        }

        self.issuance_status = next_status;

        Ok(TransitionOutcome::Applied)
    }

    pub(super) fn restore(
        id: String,
        merchant_id: String,
        external_id: String,
        purpose: ChargePurpose,
        issuance_status: IssuanceStatus,
        issuance_data: Option<IssuanceData>,
    ) -> Result<Self, ChargeError> {
        let mut charge = Self::new(id, merchant_id, external_id, purpose)?;

        charge.issuance_status = issuance_status;
        charge.issuance_data = issuance_data;

        Ok(charge)
    }

    pub(crate) fn issuance_data(&self) -> Option<&IssuanceData> {
        self.issuance_data.as_ref()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_charge(purpose: ChargePurpose) -> Result<Charge, ChargeError> {
        Charge::new(
            "charge-1".to_owned(),
            "merchant-1".to_owned(),
            "order-123".to_owned(),
            purpose,
        )
    }

    #[test]
    fn fixed_purposes_have_correct_amounts() {
        let cases = [
            (
                ChargePurpose::Purchase {
                    amount_cents: 10000,
                },
                10000,
                0,
                10000,
            ),
            (
                ChargePurpose::Withdrawal { amount_cents: 5000 },
                0,
                5000,
                5000,
            ),
            (
                ChargePurpose::Change {
                    purchase_cents: 10000,
                    withdrawal_cents: 5000,
                },
                10000,
                5000,
                15000,
            ),
        ];

        for (purpose, original, withdrawal, total) in cases {
            let charge = create_charge(purpose).expect("Valid charge");

            assert_eq!(charge.original_amount_cents(), original);
            assert_eq!(charge.withdrawal_amount_cents(), withdrawal);
            assert_eq!(charge.total_amount_cents(), total);
            assert_eq!(charge.issuance_status(), IssuanceStatus::Pending);
            assert!(charge.issuance_data().is_none());
        }
    }

    #[test]
    fn rejects_non_positive_fixed_amounts() {
        for amount in [0, -1] {
            assert!(matches!(
                create_charge(ChargePurpose::Purchase {
                    amount_cents: amount,
                }),
                Err(ChargeError::InvalidPurchaseAmount)
            ));

            assert!(matches!(
                create_charge(ChargePurpose::Withdrawal {
                    amount_cents: amount,
                }),
                Err(ChargeError::InvalidWithdrawalAmount)
            ));

            assert!(matches!(
                create_charge(ChargePurpose::Change {
                    purchase_cents: amount,
                    withdrawal_cents: 5000,
                }),
                Err(ChargeError::InvalidPurchaseAmount)
            ));

            assert!(matches!(
                create_charge(ChargePurpose::Change {
                    purchase_cents: 10000,
                    withdrawal_cents: amount,
                }),
                Err(ChargeError::InvalidWithdrawalAmount)
            ));
        }
    }

    #[test]
    fn rejects_total_amount_overflow() {
        let result = create_charge(ChargePurpose::Change {
            purchase_cents: i64::MAX,
            withdrawal_cents: 1,
        });

        assert!(matches!(result, Err(ChargeError::AmountOverflow)));
    }

    #[test]
    fn uncertain_issuance_can_be_confirmed_later() {
        let mut charge = create_charge(ChargePurpose::Purchase { amount_cents: 1000 }).unwrap();

        charge
            .apply_issuance(IssuanceObservation::Uncertain)
            .unwrap();

        assert_eq!(charge.issuance_status(), IssuanceStatus::Unknown);

        let outcome = charge
            .apply_issuance(IssuanceObservation::Confirmed)
            .unwrap();

        assert_eq!(outcome, TransitionOutcome::Applied);
        assert_eq!(charge.issuance_status(), IssuanceStatus::Issued);
    }

    #[test]
    fn late_uncertainty_preserves_confirmed_issuance() {
        let mut charge = create_charge(ChargePurpose::Purchase { amount_cents: 1000 }).unwrap();

        charge
            .apply_issuance(IssuanceObservation::Confirmed)
            .unwrap();

        let outcome = charge
            .apply_issuance(IssuanceObservation::Uncertain)
            .unwrap();

        assert_eq!(outcome, TransitionOutcome::Unchanged);
        assert_eq!(charge.issuance_status(), IssuanceStatus::Issued);
    }

    #[test]
    fn contradictory_result_returns_error_without_changing_status() {
        let mut charge = create_charge(ChargePurpose::Purchase { amount_cents: 1000 }).unwrap();

        charge
            .apply_issuance(IssuanceObservation::Confirmed)
            .unwrap();

        let result = charge.apply_issuance(IssuanceObservation::Rejected);

        let error = result.expect_err("Contradiction must be rejected");

        assert_eq!(error.current, IssuanceStatus::Issued);
        assert_eq!(error.observation, IssuanceObservation::Rejected);
        assert_eq!(charge.issuance_status(), IssuanceStatus::Issued);
    }

    #[test]
    fn definitive_results_are_idempotent_and_preserve_charge_data() {
        for (observation, expected_status) in [
            (IssuanceObservation::Confirmed, IssuanceStatus::Issued),
            (IssuanceObservation::Rejected, IssuanceStatus::Rejected),
        ] {
            let purpose = ChargePurpose::Change {
                purchase_cents: 1000,
                withdrawal_cents: 500,
            };
            let mut charge = create_charge(purpose).unwrap();

            assert_eq!(
                charge.apply_issuance(observation).unwrap(),
                TransitionOutcome::Applied
            );
            assert_eq!(
                charge.apply_issuance(observation).unwrap(),
                TransitionOutcome::Unchanged
            );

            assert_eq!(charge.issuance_status(), expected_status);
            assert_eq!(charge.id(), "charge-1");
            assert_eq!(charge.merchant_id(), "merchant-1");
            assert_eq!(charge.external_id(), "order-123");
            assert_eq!(charge.purpose(), purpose);
            assert_eq!(charge.total_amount_cents(), 1500);
        }
    }

    #[test]
    fn repeated_uncertainty_can_be_resolved_by_definitive_rejection() {
        let mut charge = create_charge(ChargePurpose::Withdrawal { amount_cents: 5000 }).unwrap();

        assert_eq!(
            charge
                .apply_issuance(IssuanceObservation::Uncertain)
                .unwrap(),
            TransitionOutcome::Applied
        );
        assert_eq!(
            charge
                .apply_issuance(IssuanceObservation::Uncertain)
                .unwrap(),
            TransitionOutcome::Unchanged
        );
        assert_eq!(charge.issuance_status(), IssuanceStatus::Unknown);
        assert_eq!(
            charge
                .apply_issuance(IssuanceObservation::Rejected)
                .unwrap(),
            TransitionOutcome::Applied
        );
        assert_eq!(
            charge
                .apply_issuance(IssuanceObservation::Uncertain)
                .unwrap(),
            TransitionOutcome::Unchanged
        );
        assert_eq!(charge.issuance_status(), IssuanceStatus::Rejected);
    }

    #[test]
    fn confirmation_after_definitive_rejection_reports_conflict() {
        let mut charge = create_charge(ChargePurpose::Purchase { amount_cents: 1000 }).unwrap();
        charge
            .apply_issuance(IssuanceObservation::Rejected)
            .unwrap();

        let error = charge
            .apply_issuance(IssuanceObservation::Confirmed)
            .expect_err("Conflicting confirmation must not replace rejection");

        assert_eq!(error.current, IssuanceStatus::Rejected);
        assert_eq!(error.observation, IssuanceObservation::Confirmed);
        assert_eq!(charge.issuance_status(), IssuanceStatus::Rejected);
    }
}
