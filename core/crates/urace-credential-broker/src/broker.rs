//! `CredentialBroker` — the public surface. Wires `EncryptedStore`,
//! `PolicyRegistry`, `HookDispatcher`, and an `AuditSink` into a single
//! authority-gated API. Every lease / revoke / rotate / ingest call runs an
//! `AuthorizationDecision` check first (fail-closed on `Deny`).

use crate::audit::{fingerprint, AuditEvent, AuditSink};
use crate::bootstrap::MasterKey;
use crate::detector::{CredentialDetector, DetectorHit};
use crate::errors::BrokerError;
use crate::hook::{HookDispatcher, HookEvent, HookSpec};
use crate::policy::PolicyRegistry;
use crate::store::EncryptedStore;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use urace_authority::AuthorizationDecision;
use zeroize::Zeroizing;

pub type CredentialId = String;

/// A short-lived credential lease. Holding this handle does NOT grant access to
/// the plaintext — plaintext is fetched via `CredentialBroker::read_lease`,
/// which re-checks the policy on every call. Handles are cheap to clone.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LeaseHandle {
    pub cred_id: CredentialId,
    pub subject: String,
    pub epoch_issued: u64,
    pub epoch_expires: u64,
    pub fingerprint_hex: String,
}

/// Raw lease returned to the caller — carries the decrypted plaintext under a
/// `Zeroizing<Vec<u8>>` guard. Dropping the `Lease` zeroes the plaintext.
pub struct Lease {
    pub handle: LeaseHandle,
    pub plaintext: Zeroizing<Vec<u8>>,
}

impl std::fmt::Debug for Lease {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lease")
            .field("handle", &self.handle)
            .field("plaintext", &"[REDACTED]")
            .finish()
    }
}

/// Per-epoch lease counters for rate limiting.
#[derive(Default)]
struct RateState {
    /// (cred_id, epoch) -> fires this epoch
    counters: BTreeMap<(String, u64), u32>,
    /// (prompt_hash_hex, fingerprint_hex) -> cred_id, for intake replay dedup
    intake_seen: BTreeMap<(String, String), CredentialId>,
}

pub struct CredentialBroker {
    store: Mutex<EncryptedStore>,
    policies: Mutex<PolicyRegistry>,
    master_key: Mutex<Option<MasterKey>>,
    audit: Arc<dyn AuditSink>,
    hook_dispatcher: Arc<dyn HookDispatcher>,
    hooks: Mutex<Vec<HookSpec>>,
    rate: Mutex<RateState>,
    detector: CredentialDetector,
}

impl CredentialBroker {
    pub fn new(audit: Arc<dyn AuditSink>, hook_dispatcher: Arc<dyn HookDispatcher>) -> Self {
        Self {
            store: Mutex::new(EncryptedStore::new()),
            policies: Mutex::new(PolicyRegistry::new()),
            master_key: Mutex::new(None),
            audit,
            hook_dispatcher,
            hooks: Mutex::new(Vec::new()),
            rate: Mutex::new(RateState::default()),
            detector: CredentialDetector::new(),
        }
    }

    /// Bootstrap — install the derived master key. Must be called before any
    /// `ingest` / `lease` / `rotate`.
    pub fn bootstrap(&self, key: MasterKey) {
        *self.master_key.lock().unwrap() = Some(key);
    }

    pub fn is_bootstrapped(&self) -> bool {
        self.master_key.lock().unwrap().is_some()
    }

    pub fn install_policy(
        &self,
        cred_id: &str,
        policy: crate::policy::CredentialPolicy,
        epoch: u64,
    ) {
        self.policies.lock().unwrap().insert(cred_id, policy);
        self.audit.record(AuditEvent::PolicyUpdated {
            cred_id: cred_id.to_string(),
            epoch,
        });
    }

    pub fn register_hook(&self, spec: HookSpec) -> Result<(), BrokerError> {
        spec.validate()?;
        self.hooks.lock().unwrap().push(spec);
        Ok(())
    }

    /// Ingest a plaintext credential under an authority decision + policy.
    pub fn ingest(
        &self,
        cred_id: &str,
        plaintext: &[u8],
        subject: &str,
        decision: &AuthorizationDecision,
        epoch: u64,
    ) -> Result<CredentialId, BrokerError> {
        self.require_allow(decision)?;
        let _policy = self
            .policies
            .lock()
            .unwrap()
            .check(cred_id, subject)?
            .clone();
        let key_guard = self.master_key.lock().unwrap();
        let key = key_guard.as_ref().ok_or(BrokerError::NotBootstrapped)?;
        self.store.lock().unwrap().insert(cred_id, plaintext, key)?;
        let fp = fingerprint(plaintext);
        let ev = AuditEvent::Ingested {
            cred_id: cred_id.to_string(),
            prompt_hash_hex: String::new(),
            fingerprint_hex: fp.clone(),
            epoch,
        };
        self.audit.record(ev.clone());
        self.fire_hooks(HookEvent::Ingested, &ev);
        Ok(cred_id.to_string())
    }

    /// Ingest from an intake-pass detection. Dedups on (prompt_hash, fingerprint)
    /// so a replayed prompt with the same credential never re-mints a new id.
    pub fn ingest_from_intake(
        &self,
        prompt_hash_hex: &str,
        hit: &DetectorHit,
        plaintext: &[u8],
        subject: &str,
        decision: &AuthorizationDecision,
        epoch: u64,
    ) -> Result<CredentialId, BrokerError> {
        self.require_allow(decision)?;
        let key_guard = self.master_key.lock().unwrap();
        let key = key_guard.as_ref().ok_or(BrokerError::NotBootstrapped)?;

        let dedup_key = (prompt_hash_hex.to_string(), hit.fingerprint_hex.clone());
        {
            let rate = self.rate.lock().unwrap();
            if rate.intake_seen.contains_key(&dedup_key) {
                return Err(BrokerError::IngestReplay);
            }
        }

        let cred_id = format!(
            "intake:{}:{}",
            &prompt_hash_hex[..8.min(prompt_hash_hex.len())],
            &hit.fingerprint_hex[..8]
        );
        self.store
            .lock()
            .unwrap()
            .insert(&cred_id, plaintext, key)?;
        self.rate
            .lock()
            .unwrap()
            .intake_seen
            .insert(dedup_key, cred_id.clone());

        let fp = fingerprint(plaintext);
        let ev = AuditEvent::Ingested {
            cred_id: cred_id.clone(),
            prompt_hash_hex: prompt_hash_hex.to_string(),
            fingerprint_hex: fp,
            epoch,
        };
        self.audit.record(ev.clone());
        let _ = subject; // reserved for per-subject ingest policies
        self.fire_hooks(HookEvent::Ingested, &ev);
        Ok(cred_id)
    }

    /// Lease a credential. Rechecks policy + rate-limit before returning
    /// plaintext. The returned `Lease` zeroizes its plaintext on drop.
    pub fn lease(
        &self,
        cred_id: &str,
        subject: &str,
        decision: &AuthorizationDecision,
        epoch: u64,
    ) -> Result<Lease, BrokerError> {
        self.require_allow(decision)?;
        let policy = self
            .policies
            .lock()
            .unwrap()
            .check(cred_id, subject)?
            .clone();
        self.enforce_rate(cred_id, epoch, policy.lease_rate_limit_per_epoch)?;
        let key_guard = self.master_key.lock().unwrap();
        let key = key_guard.as_ref().ok_or(BrokerError::NotBootstrapped)?;
        let pt = self.store.lock().unwrap().open(cred_id, key)?;
        let fp = fingerprint(&pt);
        let handle = LeaseHandle {
            cred_id: cred_id.to_string(),
            subject: subject.to_string(),
            epoch_issued: epoch,
            epoch_expires: epoch.saturating_add(policy.ttl_epochs as u64),
            fingerprint_hex: fp.clone(),
        };
        let ev = AuditEvent::LeaseGranted {
            cred_id: cred_id.to_string(),
            subject: subject.to_string(),
            fingerprint_hex: fp,
            epoch,
        };
        self.audit.record(ev.clone());
        self.fire_hooks(HookEvent::LeaseGranted, &ev);
        Ok(Lease {
            handle,
            plaintext: pt,
        })
    }

    pub fn revoke(
        &self,
        cred_id: &str,
        subject: &str,
        decision: &AuthorizationDecision,
        epoch: u64,
    ) -> Result<(), BrokerError> {
        self.require_allow(decision)?;
        self.policies.lock().unwrap().check(cred_id, subject)?;
        self.store.lock().unwrap().remove(cred_id);
        let ev = AuditEvent::LeaseRevoked {
            cred_id: cred_id.to_string(),
            subject: subject.to_string(),
            epoch,
        };
        self.audit.record(ev.clone());
        self.fire_hooks(HookEvent::LeaseRevoked, &ev);
        Ok(())
    }

    pub fn rotate(
        &self,
        cred_id: &str,
        new_plaintext: &[u8],
        subject: &str,
        decision: &AuthorizationDecision,
        epoch: u64,
    ) -> Result<(), BrokerError> {
        self.require_allow(decision)?;
        self.policies.lock().unwrap().check(cred_id, subject)?;
        let key_guard = self.master_key.lock().unwrap();
        let key = key_guard.as_ref().ok_or(BrokerError::NotBootstrapped)?;
        self.store
            .lock()
            .unwrap()
            .insert(cred_id, new_plaintext, key)?;
        let fp = fingerprint(new_plaintext);
        let ev = AuditEvent::Rotated {
            cred_id: cred_id.to_string(),
            epoch,
            new_fingerprint_hex: fp,
        };
        self.audit.record(ev.clone());
        self.fire_hooks(HookEvent::Rotated, &ev);
        Ok(())
    }

    pub fn detector(&self) -> &CredentialDetector {
        &self.detector
    }

    fn require_allow(&self, d: &AuthorizationDecision) -> Result<(), BrokerError> {
        match d {
            AuthorizationDecision::Allow => Ok(()),
            AuthorizationDecision::AllowBounded { .. } => Ok(()),
            AuthorizationDecision::Deny(reason) => {
                Err(BrokerError::AuthorityDenied(format!("deny: {reason}")))
            }
            AuthorizationDecision::Escalate(reason) => {
                Err(BrokerError::AuthorityDenied(format!("escalate: {reason}")))
            }
        }
    }

    fn enforce_rate(&self, cred_id: &str, epoch: u64, limit: u32) -> Result<(), BrokerError> {
        if limit == 0 {
            return Ok(());
        }
        let mut rate = self.rate.lock().unwrap();
        let key = (cred_id.to_string(), epoch);
        let count = rate.counters.entry(key).or_insert(0);
        if *count >= limit {
            return Err(BrokerError::RateLimited {
                cred_id: cred_id.to_string(),
                epoch,
            });
        }
        *count += 1;
        Ok(())
    }

    fn fire_hooks(&self, which: HookEvent, event: &AuditEvent) {
        let hooks = self.hooks.lock().unwrap().clone();
        for spec in hooks {
            if spec.events.contains(&which) {
                let _ = self.hook_dispatcher.dispatch(&spec, event);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audit::HmacChainedAuditSink;
    use crate::bootstrap::{derive_master_key, Argon2Params, SealedRoot};
    use crate::hook::NullHookDispatcher;
    use crate::policy::CredentialPolicy;
    use std::collections::BTreeSet;

    fn boot_broker() -> (
        CredentialBroker,
        Arc<NullHookDispatcher>,
        Arc<HmacChainedAuditSink>,
    ) {
        let audit = Arc::new(HmacChainedAuditSink::new(b"k".to_vec()));
        let hooks = Arc::new(NullHookDispatcher::new());
        let broker = CredentialBroker::new(audit.clone(), hooks.clone());
        let root = SealedRoot::new_random(Argon2Params {
            m_cost: 8192,
            t_cost: 2,
            p_cost: 1,
        });
        let key = derive_master_key("pass", &root).unwrap();
        broker.bootstrap(key);
        (broker, hooks, audit)
    }

    fn policy(subjects: &[&str], limit: u32) -> CredentialPolicy {
        CredentialPolicy {
            version: 1,
            ttl_epochs: 10,
            allowed_subjects: subjects.iter().map(|s| s.to_string()).collect(),
            scope: BTreeSet::new(),
            delegation_depth: 1,
            rotation_cadence_epochs: 100,
            lease_rate_limit_per_epoch: limit,
        }
    }

    #[test]
    fn deny_decision_blocks_every_op() {
        let (b, _, _) = boot_broker();
        b.install_policy("c1", policy(&["s"], 0), 1);
        let err = b
            .ingest(
                "c1",
                b"x",
                "s",
                &AuthorizationDecision::Deny("no".into()),
                1,
            )
            .unwrap_err();
        assert!(matches!(err, BrokerError::AuthorityDenied(_)));
    }

    #[test]
    fn allow_path_round_trips_and_audits() {
        let (b, hooks, audit) = boot_broker();
        b.install_policy("c1", policy(&["s"], 0), 1);
        b.ingest("c1", b"secret", "s", &AuthorizationDecision::Allow, 1)
            .unwrap();
        let lease = b
            .lease("c1", "s", &AuthorizationDecision::Allow, 2)
            .unwrap();
        assert_eq!(&lease.plaintext[..], b"secret");
        assert!(lease.handle.fingerprint_hex.len() == 64);
        // audit: PolicyUpdated + Ingested + LeaseGranted = 3
        assert_eq!(audit.len(), 3);
        // hook subscription empty → no fires
        assert_eq!(hooks.count(), 0);
    }

    #[test]
    fn missing_policy_denies_fail_closed() {
        let (b, _, _) = boot_broker();
        let err = b
            .ingest("ghost", b"x", "s", &AuthorizationDecision::Allow, 1)
            .unwrap_err();
        assert!(matches!(err, BrokerError::PolicyMissing(_)));
    }

    #[test]
    fn rate_limit_enforced_per_epoch() {
        let (b, _, _) = boot_broker();
        b.install_policy("c1", policy(&["s"], 1), 1);
        b.ingest("c1", b"x", "s", &AuthorizationDecision::Allow, 1)
            .unwrap();
        b.lease("c1", "s", &AuthorizationDecision::Allow, 2)
            .unwrap();
        let err = b
            .lease("c1", "s", &AuthorizationDecision::Allow, 2)
            .unwrap_err();
        assert!(matches!(err, BrokerError::RateLimited { .. }));
        // Next epoch resets.
        b.lease("c1", "s", &AuthorizationDecision::Allow, 3)
            .unwrap();
    }

    #[test]
    fn not_bootstrapped_denies_ingest() {
        let audit = Arc::new(HmacChainedAuditSink::new(b"k".to_vec()));
        let hooks = Arc::new(NullHookDispatcher::new());
        let broker = CredentialBroker::new(audit, hooks);
        broker.install_policy("c1", policy(&["s"], 0), 1);
        let err = broker
            .ingest("c1", b"x", "s", &AuthorizationDecision::Allow, 1)
            .unwrap_err();
        assert!(matches!(err, BrokerError::NotBootstrapped));
    }

    #[test]
    fn revoke_removes_record() {
        let (b, _, _) = boot_broker();
        b.install_policy("c1", policy(&["s"], 0), 1);
        b.ingest("c1", b"x", "s", &AuthorizationDecision::Allow, 1)
            .unwrap();
        b.revoke("c1", "s", &AuthorizationDecision::Allow, 2)
            .unwrap();
        let err = b
            .lease("c1", "s", &AuthorizationDecision::Allow, 3)
            .unwrap_err();
        assert!(matches!(err, BrokerError::NotFound(_)));
    }

    #[test]
    fn rotate_swaps_plaintext() {
        let (b, _, _) = boot_broker();
        b.install_policy("c1", policy(&["s"], 0), 1);
        b.ingest("c1", b"old", "s", &AuthorizationDecision::Allow, 1)
            .unwrap();
        b.rotate("c1", b"new", "s", &AuthorizationDecision::Allow, 2)
            .unwrap();
        let lease = b
            .lease("c1", "s", &AuthorizationDecision::Allow, 3)
            .unwrap();
        assert_eq!(&lease.plaintext[..], b"new");
    }

    #[test]
    fn hooks_fire_only_for_subscribed_events() {
        let (b, hooks, _) = boot_broker();
        let spec = HookSpec {
            version: 1,
            name: "oncall".into(),
            events: [HookEvent::LeaseGranted].into_iter().collect(),
            webhook_url: "https://alerts.example/x".into(),
            rate_limit_per_epoch: 60,
        };
        b.register_hook(spec).unwrap();
        b.install_policy("c1", policy(&["s"], 0), 1);
        b.ingest("c1", b"x", "s", &AuthorizationDecision::Allow, 1)
            .unwrap(); // not subscribed
        b.lease("c1", "s", &AuthorizationDecision::Allow, 2)
            .unwrap(); // subscribed
        assert_eq!(hooks.count(), 1);
    }
}
