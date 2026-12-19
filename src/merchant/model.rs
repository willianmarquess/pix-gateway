use serde::Deserialize;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MerchantStatus {
    Active,
    Inactive,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum Capability {
    ImmediateCharge,
    Withdrawal,
    Change,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum TransactionDenied {
    #[error("merchant is inactive")]
    Inactive,

    #[error("capability {0:?} is not enabled")]
    CapabilityNotEnabled(Capability),
}

#[derive(Debug)]
pub(crate) struct Merchant {
    id: String,
    status: MerchantStatus,
    capabilities: Vec<Capability>,
}

impl Merchant {
    pub(crate) fn new(id: String, status: MerchantStatus, capabilities: Vec<Capability>) -> Self {
        Self {
            id,
            status,
            capabilities,
        }
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn can_transact(&self, capability: Capability) -> bool {
        self.ensure_can_transact(capability).is_ok()
    }

    pub(crate) fn ensure_can_transact(
        &self,
        capability: Capability,
    ) -> Result<(), TransactionDenied> {
        if self.status != MerchantStatus::Active {
            return Err(TransactionDenied::Inactive);
        }

        if !self.capabilities.contains(&capability) {
            return Err(TransactionDenied::CapabilityNotEnabled(capability));
        }

        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn inactive_merchant_cannot_transact() {
        let merchant = Merchant::new(
            "merchant-1".to_owned(),
            MerchantStatus::Inactive,
            vec![Capability::ImmediateCharge],
        );

        assert!(!merchant.can_transact(Capability::ImmediateCharge));
    }

    #[test]
    fn active_merchant_with_capability_can_transact() {
        let merchant = Merchant::new(
            "merchant-1".to_owned(),
            MerchantStatus::Active,
            vec![Capability::ImmediateCharge],
        );

        assert!(
            merchant
                .ensure_can_transact(Capability::ImmediateCharge)
                .is_ok()
        );
    }

    #[test]
    fn active_merchant_without_capability_is_denied() {
        let merchant = Merchant::new(
            "merchant-1".to_owned(),
            MerchantStatus::Active,
            vec![Capability::ImmediateCharge],
        );

        let result = merchant.ensure_can_transact(Capability::Withdrawal);

        assert!(matches!(
            result,
            Err(TransactionDenied::CapabilityNotEnabled(
                Capability::Withdrawal
            ))
        ));
    }
}
