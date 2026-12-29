use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};

#[derive(Debug, Default, Clone)]
pub struct RevocationRegistry {
    inner: Arc<RwLock<RevocationState>>,
}

#[derive(Debug, Default)]
struct RevocationState {
    epochs: HashMap<String, u64>,
    revoked_cids: HashSet<String>,
}

impl RevocationRegistry {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn revoke_credential(&self, cid: &str) {
        self.inner
            .write()
            .unwrap()
            .revoked_cids
            .insert(cid.to_owned());
    }
    pub fn revoke_principal_epoch(&self, principal_id: &str) {
        let mut s = self.inner.write().unwrap();
        *s.epochs.entry(principal_id.to_owned()).or_insert(0) += 1;
    }
    pub fn is_revoked(&self, cid: &str) -> bool {
        self.inner.read().unwrap().revoked_cids.contains(cid)
    }
    pub fn current_epoch(&self, principal_id: &str) -> u64 {
        *self
            .inner
            .read()
            .unwrap()
            .epochs
            .get(principal_id)
            .unwrap_or(&0)
    }
    pub fn is_epoch_valid(&self, principal_id: &str, grant_epoch: u64) -> bool {
        grant_epoch >= self.current_epoch(principal_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_revoke_by_id() {
        let r = RevocationRegistry::new();
        r.revoke_credential("cred-abc");
        assert!(r.is_revoked("cred-abc"));
        assert!(!r.is_revoked("cred-xyz"));
    }
    #[test]
    fn test_epoch_invalidates_old_grants() {
        let r = RevocationRegistry::new();
        assert!(r.is_epoch_valid("alice", 0));
        r.revoke_principal_epoch("alice");
        assert!(!r.is_epoch_valid("alice", 0));
        assert!(r.is_epoch_valid("alice", 1));
    }
    #[test]
    fn test_multiple_revocations() {
        let r = RevocationRegistry::new();
        r.revoke_principal_epoch("bob");
        r.revoke_principal_epoch("bob");
        assert!(!r.is_epoch_valid("bob", 1));
        assert!(r.is_epoch_valid("bob", 2));
    }
    #[test]
    fn test_revocation_isolated_per_principal() {
        let r = RevocationRegistry::new();
        r.revoke_principal_epoch("alice");
        assert!(r.is_epoch_valid("bob", 0));
    }
}
