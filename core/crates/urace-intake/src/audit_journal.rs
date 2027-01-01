//! Phase 0d.18 — Pipeline audit journal + `GoalCreatedByIntent` + replay.
//!
//! The intent ledger (0d.9) chains admitted GoalSpecs only. The audit journal
//! captures the whole pipeline: prompts received, parses admitted or rejected,
//! goals created *by* intents, dispatches, commits, failures, rollbacks. Every
//! event carries an HMAC chain hash so an auditor can replay the entire
//! intake session byte-identically from genesis.
//!
//! The journal is append-only; event ordering is frozen at write time; events
//! encode as canonical JSON (BTreeMap-backed serde_json) so the chain survives
//! cross-platform replay.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::VerbId;
use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

type HmacSha256 = Hmac<Sha256>;

pub const CHAIN_KEY_LEN: usize = 32;
pub const GENESIS_HEAD: [u8; 32] = [0u8; 32];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub enum IntakeEvent {
    PromptReceived {
        prompt_hash_hex: String,
    },
    ParseAdmitted {
        goal_hash_hex: String,
        parse_cost_units: u64,
    },
    ParseRejected {
        prompt_hash_hex: String,
        reason: String,
    },
    GoalCreatedByIntent {
        parent_intent_seq: u64,
        goal_hash_hex: String,
    },
    IntentDispatched {
        intent_seq: u64,
        verb: VerbId,
    },
    IntentCommitted {
        intent_seq: u64,
    },
    IntentFailed {
        intent_seq: u64,
        reason: String,
    },
    RollbackEmitted {
        of_intent_seq: u64,
        rollback_count: u32,
    },
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JournalEntry {
    pub seq: u64,
    pub event: IntakeEvent,
    pub payload_hash_hex: String,
    pub chain_hash_hex: String,
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum JournalError {
    #[error("chain key must be exactly {expected} bytes, got {got}")]
    InvalidChainKey { expected: usize, got: usize },
    #[error("canonical serialization failed: {0}")]
    CanonicalSerFailed(String),
    #[error("replay mismatch at seq {seq}")]
    ReplayMismatch { seq: u64 },
    #[error("empty journal cannot be verified against a non-genesis head")]
    EmptyJournal,
}

#[derive(Debug)]
pub struct AuditJournal {
    chain_key: [u8; CHAIN_KEY_LEN],
    chain_head: [u8; 32],
    seq: u64,
    entries: Vec<JournalEntry>,
}

impl AuditJournal {
    pub fn new(chain_key: [u8; CHAIN_KEY_LEN]) -> Self {
        Self {
            chain_key,
            chain_head: GENESIS_HEAD,
            seq: 0,
            entries: Vec::new(),
        }
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn chain_head(&self) -> [u8; 32] {
        self.chain_head
    }

    pub fn entries(&self) -> &[JournalEntry] {
        &self.entries
    }

    pub fn append(&mut self, event: IntakeEvent) -> Result<JournalEntry, JournalError> {
        let payload = serde_json::to_vec(&event)
            .map_err(|e| JournalError::CanonicalSerFailed(e.to_string()))?;
        let payload_hash = sha256(&payload);
        let chain_hash = chain_step(&self.chain_key, &self.chain_head, self.seq, &payload_hash);
        let entry = JournalEntry {
            seq: self.seq,
            event,
            payload_hash_hex: hex::encode(payload_hash),
            chain_hash_hex: hex::encode(chain_hash),
        };
        self.chain_head = chain_hash;
        self.seq = self.seq.saturating_add(1);
        self.entries.push(entry.clone());
        Ok(entry)
    }

    /// Convenience wrappers so callers never hand-build events.
    pub fn record_prompt_received(&mut self, prompt: &str) -> Result<JournalEntry, JournalError> {
        self.append(IntakeEvent::PromptReceived {
            prompt_hash_hex: hex::encode(sha256(prompt.as_bytes())),
        })
    }

    pub fn record_parse_admitted(
        &mut self,
        goal: &GoalSpec,
        parse_cost_units: u64,
    ) -> Result<JournalEntry, JournalError> {
        let bytes = serde_json::to_vec(goal)
            .map_err(|e| JournalError::CanonicalSerFailed(e.to_string()))?;
        self.append(IntakeEvent::ParseAdmitted {
            goal_hash_hex: hex::encode(sha256(&bytes)),
            parse_cost_units,
        })
    }

    pub fn record_parse_rejected(
        &mut self,
        prompt: &str,
        reason: impl Into<String>,
    ) -> Result<JournalEntry, JournalError> {
        self.append(IntakeEvent::ParseRejected {
            prompt_hash_hex: hex::encode(sha256(prompt.as_bytes())),
            reason: reason.into(),
        })
    }

    pub fn record_goal_created_by_intent(
        &mut self,
        parent_intent_seq: u64,
        goal: &GoalSpec,
    ) -> Result<JournalEntry, JournalError> {
        let bytes = serde_json::to_vec(goal)
            .map_err(|e| JournalError::CanonicalSerFailed(e.to_string()))?;
        self.append(IntakeEvent::GoalCreatedByIntent {
            parent_intent_seq,
            goal_hash_hex: hex::encode(sha256(&bytes)),
        })
    }

    pub fn record_intent_dispatched(
        &mut self,
        intent_seq: u64,
        verb: VerbId,
    ) -> Result<JournalEntry, JournalError> {
        self.append(IntakeEvent::IntentDispatched { intent_seq, verb })
    }

    pub fn record_intent_committed(
        &mut self,
        intent_seq: u64,
    ) -> Result<JournalEntry, JournalError> {
        self.append(IntakeEvent::IntentCommitted { intent_seq })
    }

    pub fn record_intent_failed(
        &mut self,
        intent_seq: u64,
        reason: impl Into<String>,
    ) -> Result<JournalEntry, JournalError> {
        self.append(IntakeEvent::IntentFailed {
            intent_seq,
            reason: reason.into(),
        })
    }

    pub fn record_rollback_emitted(
        &mut self,
        of_intent_seq: u64,
        rollback_count: u32,
    ) -> Result<JournalEntry, JournalError> {
        self.append(IntakeEvent::RollbackEmitted {
            of_intent_seq,
            rollback_count,
        })
    }

    pub fn verify_chain(
        chain_key: &[u8],
        entries: &[JournalEntry],
    ) -> Result<[u8; 32], JournalError> {
        if chain_key.len() != CHAIN_KEY_LEN {
            return Err(JournalError::InvalidChainKey {
                expected: CHAIN_KEY_LEN,
                got: chain_key.len(),
            });
        }
        let mut head = GENESIS_HEAD;
        for (idx, e) in entries.iter().enumerate() {
            if e.seq as usize != idx {
                return Err(JournalError::ReplayMismatch { seq: e.seq });
            }
            let payload = serde_json::to_vec(&e.event)
                .map_err(|err| JournalError::CanonicalSerFailed(err.to_string()))?;
            let payload_hash = sha256(&payload);
            if hex::encode(payload_hash) != e.payload_hash_hex {
                return Err(JournalError::ReplayMismatch { seq: e.seq });
            }
            let step = chain_step(chain_key, &head, e.seq, &payload_hash);
            if hex::encode(step) != e.chain_hash_hex {
                return Err(JournalError::ReplayMismatch { seq: e.seq });
            }
            head = step;
        }
        Ok(head)
    }
}

fn sha256(bytes: &[u8]) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(bytes);
    h.finalize().into()
}

fn chain_step(key: &[u8], prev: &[u8; 32], seq: u64, payload_hash: &[u8; 32]) -> [u8; 32] {
    let mut mac = HmacSha256::new_from_slice(key).expect("HMAC accepts any key length");
    mac.update(prev);
    mac.update(&seq.to_be_bytes());
    mac.update(payload_hash);
    let tag = mac.finalize().into_bytes();
    let mut out = [0u8; 32];
    out.copy_from_slice(&tag);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::catalog_v1_hash;
    use std::collections::BTreeMap;

    fn key() -> [u8; CHAIN_KEY_LEN] {
        [9u8; CHAIN_KEY_LEN]
    }

    fn goal(title: &str) -> GoalSpec {
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb: VerbId::AuthorityResolve,
            scope: "implementation".into(),
            title: title.into(),
            reason: None,
            args: BTreeMap::new(),
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    #[test]
    fn empty_journal_has_genesis_head() {
        let j = AuditJournal::new(key());
        assert_eq!(j.chain_head(), GENESIS_HEAD);
        assert!(j.is_empty());
    }

    #[test]
    fn append_advances_chain() {
        let mut j = AuditJournal::new(key());
        let before = j.chain_head();
        j.record_prompt_received("mint 10").expect("ok");
        assert_ne!(j.chain_head(), before);
    }

    #[test]
    fn seq_is_monotonic() {
        let mut j = AuditJournal::new(key());
        let a = j.record_prompt_received("a").expect("a");
        let b = j.record_prompt_received("b").expect("b");
        assert_eq!(a.seq, 0);
        assert_eq!(b.seq, 1);
    }

    #[test]
    fn full_lifecycle_replays_cleanly() {
        let mut j = AuditJournal::new(key());
        j.record_prompt_received("mint 10 UCR").expect("ok");
        j.record_parse_admitted(&goal("mint"), 1_700).expect("ok");
        j.record_intent_dispatched(0, VerbId::LedgerTokenMint)
            .expect("ok");
        j.record_goal_created_by_intent(0, &goal("sub"))
            .expect("ok");
        j.record_intent_committed(0).expect("ok");
        let head = AuditJournal::verify_chain(&key(), j.entries()).expect("replay");
        assert_eq!(head, j.chain_head());
    }

    #[test]
    fn replay_detects_tamper_in_event() {
        let mut j = AuditJournal::new(key());
        j.record_parse_rejected("mint", "bad verb").expect("ok");
        let mut tampered = j.entries().to_vec();
        if let IntakeEvent::ParseRejected { reason, .. } = &mut tampered[0].event {
            *reason = "HIJACK".into();
        }
        let err = AuditJournal::verify_chain(&key(), &tampered).unwrap_err();
        assert!(matches!(err, JournalError::ReplayMismatch { .. }));
    }

    #[test]
    fn replay_detects_sequence_skip() {
        let mut j = AuditJournal::new(key());
        j.record_prompt_received("a").expect("ok");
        j.record_prompt_received("b").expect("ok");
        let mut tampered = j.entries().to_vec();
        tampered.remove(0);
        let err = AuditJournal::verify_chain(&key(), &tampered).unwrap_err();
        assert!(matches!(err, JournalError::ReplayMismatch { .. }));
    }

    #[test]
    fn wrong_key_rejects_replay() {
        let mut j = AuditJournal::new(key());
        j.record_prompt_received("x").expect("ok");
        let wrong = [0u8; CHAIN_KEY_LEN];
        let err = AuditJournal::verify_chain(&wrong, j.entries()).unwrap_err();
        assert!(matches!(err, JournalError::ReplayMismatch { .. }));
    }

    #[test]
    fn invalid_key_length_rejected() {
        let mut j = AuditJournal::new(key());
        j.record_prompt_received("x").expect("ok");
        let err = AuditJournal::verify_chain(&[0u8; 8], j.entries()).unwrap_err();
        assert_eq!(
            err,
            JournalError::InvalidChainKey {
                expected: CHAIN_KEY_LEN,
                got: 8,
            }
        );
    }

    #[test]
    fn goal_created_by_intent_records_parent() {
        let mut j = AuditJournal::new(key());
        let e = j
            .record_goal_created_by_intent(42, &goal("child"))
            .expect("ok");
        match e.event {
            IntakeEvent::GoalCreatedByIntent {
                parent_intent_seq, ..
            } => assert_eq!(parent_intent_seq, 42),
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn rollback_emitted_records_scope() {
        let mut j = AuditJournal::new(key());
        let e = j.record_rollback_emitted(7, 3).expect("ok");
        match e.event {
            IntakeEvent::RollbackEmitted {
                of_intent_seq,
                rollback_count,
            } => {
                assert_eq!(of_intent_seq, 7);
                assert_eq!(rollback_count, 3);
            }
            _ => panic!("wrong variant"),
        }
    }
}
