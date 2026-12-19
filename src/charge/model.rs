#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum IssuanceStatus {
    Pending,
}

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
}
