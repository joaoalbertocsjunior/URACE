//! Settlement instruction model and adapter trait for external rail settlement.

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SettlementInstruction {
    pub instruction_id: String,
    pub entitlement_id: String,
    pub funding_source_id: String,
    pub amount_units: u64,
    /// Rail-specific recipient address (Lightning node pubkey, EVM address, etc.).
    pub recipient_address: String,
    /// Legacy alias — kept for backward compat; mirrors `recipient_address`.
    pub recipient: String,
    pub rail: SettlementRail,
    pub idempotency_key: String,
    pub status: SettlementStatus,
    pub created_at_ms: u64,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum SettlementRail {
    Lightning,
    Evm,
    Bank,
    Internal,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum SettlementStatus {
    Pending,
    Submitted,
    Confirmed,
    Failed(String),
}

impl SettlementInstruction {
    pub fn new(
        entitlement_id: &str,
        funding_source_id: &str,
        amount_units: u64,
        recipient: &str,
        rail: SettlementRail,
    ) -> Self {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64;
        Self {
            instruction_id: uuid::Uuid::now_v7().to_string(),
            entitlement_id: entitlement_id.to_owned(),
            funding_source_id: funding_source_id.to_owned(),
            amount_units,
            recipient_address: recipient.to_owned(),
            recipient: recipient.to_owned(),
            rail,
            idempotency_key: uuid::Uuid::now_v7().to_string(),
            status: SettlementStatus::Pending,
            created_at_ms: now,
        }
    }

    /// Transition to `Confirmed`. No-op if already confirmed.
    pub fn confirm(&mut self) {
        self.status = SettlementStatus::Confirmed;
    }

    /// Transition to `Failed`. No-op if already failed.
    pub fn fail(&mut self) {
        self.status = SettlementStatus::Failed(String::new());
    }
}

pub trait SettlementAdapter: Send + Sync {
    fn submit(&self, instruction: &SettlementInstruction) -> SettlementStatus;
    fn rail(&self) -> SettlementRail;
}

pub struct InternalSettlementAdapter;

impl SettlementAdapter for InternalSettlementAdapter {
    fn submit(&self, _instruction: &SettlementInstruction) -> SettlementStatus {
        SettlementStatus::Confirmed
    }

    fn rail(&self) -> SettlementRail {
        SettlementRail::Internal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn instruction_id_is_non_empty_uuid_v7() {
        let inst = SettlementInstruction::new("ent-1", "fund-1", 100, "alice", SettlementRail::Internal);
        // UUID v7 strings are 36 chars; version nibble is '7'.
        assert_eq!(inst.instruction_id.len(), 36);
        assert_eq!(inst.instruction_id.chars().nth(14), Some('7'));
    }

    #[test]
    fn internal_adapter_confirms() {
        let adapter = InternalSettlementAdapter;
        let inst = SettlementInstruction::new("ent-2", "fund-2", 50, "bob", SettlementRail::Internal);
        assert_eq!(adapter.submit(&inst), SettlementStatus::Confirmed);
    }

    #[test]
    fn status_starts_as_pending() {
        let inst = SettlementInstruction::new("ent-3", "fund-3", 10, "carol", SettlementRail::Evm);
        assert_eq!(inst.status, SettlementStatus::Pending);
    }

    #[test]
    fn idempotency_key_is_uuid_v7() {
        let inst = SettlementInstruction::new("ent-4", "fund-4", 1, "dave", SettlementRail::Lightning);
        assert_eq!(inst.idempotency_key.len(), 36);
        assert_eq!(inst.idempotency_key.chars().nth(14), Some('7'));
    }

    #[test]
    fn confirm_transitions_status() {
        let mut inst = SettlementInstruction::new("ent-5", "fund-5", 10, "eve", SettlementRail::Bank);
        assert_eq!(inst.status, SettlementStatus::Pending);
        inst.confirm();
        assert_eq!(inst.status, SettlementStatus::Confirmed);
    }

    #[test]
    fn fail_transitions_status() {
        let mut inst = SettlementInstruction::new("ent-6", "fund-6", 10, "frank", SettlementRail::Evm);
        inst.fail();
        assert!(matches!(inst.status, SettlementStatus::Failed(_)));
    }
}
