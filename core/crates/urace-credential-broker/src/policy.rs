//! Per-credential policy — TTL, scope-set, delegation depth, rotation cadence,
//! lease rate-limit per epoch. Fail-closed: a missing policy entry is a Denied.

use crate::errors::BrokerError;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CredentialPolicy {
    pub version: u32,
    /// Lease TTL (in epochs).
    pub ttl_epochs: u32,
    /// Subjects (role / SPIFFE id / executor adapter name) allowed to lease.
    pub allowed_subjects: BTreeSet<String>,
    /// Scope tags that bound how the leased credential may be used.
    pub scope: BTreeSet<String>,
    /// Max delegation chain length when lease is further delegated.
    pub delegation_depth: u8,
    /// Governance-mandated rotation cadence, in epochs. 0 = no auto-rotation.
    pub rotation_cadence_epochs: u32,
    /// Maximum lease grants per epoch across all subjects. 0 = no limit.
    pub lease_rate_limit_per_epoch: u32,
}

impl CredentialPolicy {
    pub fn permits(&self, subject: &str) -> bool {
        self.allowed_subjects.is_empty() || self.allowed_subjects.contains(subject)
    }
}

/// Registry of credential policies. Fail-closed — missing entry denies.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
pub struct PolicyRegistry {
    policies: BTreeMap<String, CredentialPolicy>,
}

impl PolicyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, cred_id: &str, policy: CredentialPolicy) {
        self.policies.insert(cred_id.to_string(), policy);
    }

    pub fn remove(&mut self, cred_id: &str) -> Option<CredentialPolicy> {
        self.policies.remove(cred_id)
    }

    pub fn get(&self, cred_id: &str) -> Result<&CredentialPolicy, BrokerError> {
        self.policies
            .get(cred_id)
            .ok_or_else(|| BrokerError::PolicyMissing(cred_id.to_string()))
    }

    pub fn check(&self, cred_id: &str, subject: &str) -> Result<&CredentialPolicy, BrokerError> {
        let p = self.get(cred_id)?;
        if p.permits(subject) {
            Ok(p)
        } else {
            Err(BrokerError::Denied {
                cred_id: cred_id.to_string(),
                subject: subject.to_string(),
            })
        }
    }

    pub fn len(&self) -> usize {
        self.policies.len()
    }

    pub fn is_empty(&self) -> bool {
        self.policies.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy_with(subjects: &[&str]) -> CredentialPolicy {
        CredentialPolicy {
            version: 1,
            ttl_epochs: 10,
            allowed_subjects: subjects.iter().map(|s| s.to_string()).collect(),
            scope: BTreeSet::new(),
            delegation_depth: 1,
            rotation_cadence_epochs: 100,
            lease_rate_limit_per_epoch: 10,
        }
    }

    #[test]
    fn missing_entry_denies_fail_closed() {
        let reg = PolicyRegistry::new();
        let err = reg.check("nope", "sub").unwrap_err();
        assert!(matches!(err, BrokerError::PolicyMissing(_)));
    }

    #[test]
    fn allowed_subject_passes() {
        let mut reg = PolicyRegistry::new();
        reg.insert("c1", policy_with(&["exec-claude"]));
        assert!(reg.check("c1", "exec-claude").is_ok());
    }

    #[test]
    fn disallowed_subject_denied() {
        let mut reg = PolicyRegistry::new();
        reg.insert("c1", policy_with(&["exec-claude"]));
        let err = reg.check("c1", "exec-codex").unwrap_err();
        assert!(matches!(err, BrokerError::Denied { .. }));
    }

    #[test]
    fn empty_subjects_treated_as_allow_all_subjects() {
        let mut reg = PolicyRegistry::new();
        reg.insert("c1", policy_with(&[]));
        assert!(reg.check("c1", "any").is_ok());
    }
}
