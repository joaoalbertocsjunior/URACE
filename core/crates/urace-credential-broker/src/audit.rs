//! HMAC-chained audit for the broker. One event per lease / revoke / rotate /
//! ingest. Plaintext never touches the sink — only a `sha256(cred_plaintext)`
//! fingerprint plus event-level metadata.

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::sync::Mutex;

type HmacSha256 = Hmac<Sha256>;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum AuditEvent {
    LeaseGranted {
        cred_id: String,
        subject: String,
        fingerprint_hex: String,
        epoch: u64,
    },
    LeaseRevoked {
        cred_id: String,
        subject: String,
        epoch: u64,
    },
    Rotated {
        cred_id: String,
        epoch: u64,
        new_fingerprint_hex: String,
    },
    Ingested {
        cred_id: String,
        prompt_hash_hex: String,
        fingerprint_hex: String,
        epoch: u64,
    },
    PolicyUpdated {
        cred_id: String,
        epoch: u64,
    },
}

/// Trait so callers can plug their own sink (e.g. `urace-ledger` journal).
pub trait AuditSink: Send + Sync {
    fn record(&self, event: AuditEvent);
    /// Number of events accepted.
    fn len(&self) -> usize;
    /// True when no events have been recorded.
    fn is_empty(&self) -> bool {
        self.len() == 0
    }
    /// For tests and inspection — latest hmac chain head.
    fn head_hex(&self) -> Option<String>;
}

/// In-memory HMAC-chained sink. Each event is `HMAC(key, prev_hmac ‖ json(event))`.
pub struct HmacChainedAuditSink {
    key: Vec<u8>,
    state: Mutex<HmacChainState>,
}

#[derive(Default)]
struct HmacChainState {
    events: Vec<(AuditEvent, String)>,
    head: Option<String>,
}

impl HmacChainedAuditSink {
    pub fn new(key: impl Into<Vec<u8>>) -> Self {
        Self {
            key: key.into(),
            state: Mutex::new(HmacChainState::default()),
        }
    }

    fn compute(&self, prev: Option<&str>, event: &AuditEvent) -> String {
        let mut mac = HmacSha256::new_from_slice(&self.key)
            .expect("HMAC accepts any key length");
        if let Some(p) = prev {
            mac.update(p.as_bytes());
        }
        let serialized = serde_json::to_vec(event).expect("audit event serializable");
        mac.update(&serialized);
        hex::encode(mac.finalize().into_bytes())
    }

    /// Verify the chain replays byte-identically. Used by tests + boot-time
    /// integrity checks.
    pub fn verify(&self) -> bool {
        let state = self.state.lock().unwrap();
        let mut prev: Option<String> = None;
        for (ev, expected) in state.events.iter() {
            let got = self.compute(prev.as_deref(), ev);
            if &got != expected {
                return false;
            }
            prev = Some(got);
        }
        prev == state.head
    }

    pub fn events(&self) -> Vec<(AuditEvent, String)> {
        self.state.lock().unwrap().events.clone()
    }
}

impl AuditSink for HmacChainedAuditSink {
    fn record(&self, event: AuditEvent) {
        let mut st = self.state.lock().unwrap();
        let hmac = self.compute(st.head.as_deref(), &event);
        st.events.push((event, hmac.clone()));
        st.head = Some(hmac);
    }
    fn len(&self) -> usize {
        self.state.lock().unwrap().events.len()
    }
    fn head_hex(&self) -> Option<String> {
        self.state.lock().unwrap().head.clone()
    }
}

/// Fingerprint helper. `sha256(cred_plaintext)` — never reversible.
pub fn fingerprint(plaintext: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(plaintext);
    hex::encode(h.finalize())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chain_replay_verifies() {
        let sink = HmacChainedAuditSink::new(b"k".to_vec());
        sink.record(AuditEvent::LeaseGranted {
            cred_id: "c1".into(),
            subject: "s".into(),
            fingerprint_hex: "ff".into(),
            epoch: 1,
        });
        sink.record(AuditEvent::LeaseRevoked {
            cred_id: "c1".into(),
            subject: "s".into(),
            epoch: 2,
        });
        assert_eq!(sink.len(), 2);
        assert!(sink.verify());
    }

    #[test]
    fn different_key_breaks_verify() {
        let sink = HmacChainedAuditSink::new(b"k".to_vec());
        sink.record(AuditEvent::LeaseGranted {
            cred_id: "c1".into(),
            subject: "s".into(),
            fingerprint_hex: "ff".into(),
            epoch: 1,
        });
        // Tamper: swap in a sink with a different key and re-verify the events.
        let other = HmacChainedAuditSink::new(b"k2".to_vec());
        for (ev, _) in sink.events() {
            other.record(ev);
        }
        // `other` is internally consistent under its own key; cross-key
        // comparison via head_hex() must differ.
        assert_ne!(sink.head_hex(), other.head_hex());
    }

    #[test]
    fn fingerprint_hides_plaintext() {
        let fp = fingerprint(b"sk-top-secret-abcd");
        assert_eq!(fp.len(), 64);
        assert!(!fp.contains("sk-"));
    }
}
