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
    /// Peg rate snapshot at instruction creation time (sats or stablecoin units per UCR base unit).
    /// Frozen at build time — existing entitlements are NOT retroactively repriced on peg change.
    #[serde(default = "default_peg_rate")]
    pub peg_rate: u64,
    /// Oracle ID that validated pool backing at settlement time; `None` for pre-PR-B legacy rows.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pool_backing_oracle_id: Option<String>,
}

fn default_peg_rate() -> u64 {
    1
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
        Self::new_with_peg(
            entitlement_id,
            funding_source_id,
            amount_units,
            recipient,
            rail,
            1,
        )
    }

    /// Construct with an explicit peg rate snapshot.
    ///
    /// Pass the current rail's peg rate so the instruction records the peg-of-record
    /// at creation time. Existing instructions are NOT retroactively repriced.
    pub fn new_with_peg(
        entitlement_id: &str,
        funding_source_id: &str,
        amount_units: u64,
        recipient: &str,
        rail: SettlementRail,
        peg_rate: u64,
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
            peg_rate,
            pool_backing_oracle_id: None,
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
        let inst =
            SettlementInstruction::new("ent-1", "fund-1", 100, "alice", SettlementRail::Internal);
        // UUID v7 strings are 36 chars; version nibble is '7'.
        assert_eq!(inst.instruction_id.len(), 36);
        assert_eq!(inst.instruction_id.chars().nth(14), Some('7'));
    }

    #[test]
    fn internal_adapter_confirms() {
        let adapter = InternalSettlementAdapter;
        let inst =
            SettlementInstruction::new("ent-2", "fund-2", 50, "bob", SettlementRail::Internal);
        assert_eq!(adapter.submit(&inst), SettlementStatus::Confirmed);
    }

    #[test]
    fn status_starts_as_pending() {
        let inst = SettlementInstruction::new("ent-3", "fund-3", 10, "carol", SettlementRail::Evm);
        assert_eq!(inst.status, SettlementStatus::Pending);
    }

    #[test]
    fn idempotency_key_is_uuid_v7() {
        let inst =
            SettlementInstruction::new("ent-4", "fund-4", 1, "dave", SettlementRail::Lightning);
        assert_eq!(inst.idempotency_key.len(), 36);
        assert_eq!(inst.idempotency_key.chars().nth(14), Some('7'));
    }

    #[test]
    fn confirm_transitions_status() {
        let mut inst =
            SettlementInstruction::new("ent-5", "fund-5", 10, "eve", SettlementRail::Bank);
        assert_eq!(inst.status, SettlementStatus::Pending);
        inst.confirm();
        assert_eq!(inst.status, SettlementStatus::Confirmed);
    }

    #[test]
    fn fail_transitions_status() {
        let mut inst =
            SettlementInstruction::new("ent-6", "fund-6", 10, "frank", SettlementRail::Evm);
        inst.fail();
        assert!(matches!(inst.status, SettlementStatus::Failed(_)));
    }

    #[test]
    fn new_peg_rate_defaults_to_one() {
        let inst =
            SettlementInstruction::new("ent-7", "fund-7", 100, "grace", SettlementRail::Lightning);
        assert_eq!(inst.peg_rate, 1);
    }

    #[test]
    fn new_with_peg_stores_rate() {
        let inst = SettlementInstruction::new_with_peg(
            "ent-8",
            "fund-8",
            100,
            "heidi",
            SettlementRail::Evm,
            50,
        );
        assert_eq!(inst.peg_rate, 50);
    }

    #[test]
    fn peg_rate_deserialises_with_default_when_absent() {
        // Existing JSON without peg_rate must deserialise with default=1.
        let json = r#"{
            "instruction_id": "00000000-0000-7000-0000-000000000001",
            "entitlement_id": "ent-old",
            "funding_source_id": "fund-old",
            "amount_units": 500,
            "recipient_address": "alice",
            "recipient": "alice",
            "rail": "Internal",
            "idempotency_key": "00000000-0000-7000-0000-000000000002",
            "status": "Pending",
            "created_at_ms": 0
        }"#;
        let inst: SettlementInstruction = serde_json::from_str(json).unwrap();
        assert_eq!(inst.peg_rate, 1, "missing peg_rate must default to 1");
    }
}
