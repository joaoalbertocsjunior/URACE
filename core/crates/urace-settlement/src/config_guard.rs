//! Settlement config integrity guard.
//!
//! Persists a SHA-256 fingerprint of the settlement runtime config to
//! `state/settlement_config.fingerprint`. On startup, compares the current
//! fingerprint against the stored one. A mismatch means the rail, EVM address,
//! or Lightning credentials changed since the last trusted run — the daemon
//! refuses to start and asks the operator to acknowledge.
//!
//! Recovery: delete `state/settlement_config.fingerprint` to reset the baseline.

use std::path::{Path, PathBuf};

/// Signals that the settlement config changed since the last trusted startup.
#[derive(Debug)]
pub struct ConfigChanged {
    /// Fingerprint from the last trusted run.
    pub stored: String,
    /// Fingerprint computed from the current config + env.
    pub current: String,
}

impl std::fmt::Display for ConfigChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "settlement config fingerprint changed: stored={}, current={}",
            &self.stored[..8.min(self.stored.len())],
            &self.current[..8.min(self.current.len())],
        )
    }
}

/// Persists and verifies the settlement runtime fingerprint across daemon restarts.
pub struct SettlementConfigGuard {
    state_path: PathBuf,
}

impl SettlementConfigGuard {
    pub fn new(state_dir: &Path) -> Self {
        Self {
            state_path: state_dir.join("settlement_config.fingerprint"),
        }
    }

    /// Compare `current` against the stored fingerprint.
    ///
    /// - `Ok(())` — first run (no stored file) or fingerprint matches; safe to proceed.
    /// - `Err(ConfigChanged)` — fingerprint changed; operator acknowledgment required.
    pub fn check(&self, current: &str) -> Result<(), ConfigChanged> {
        match std::fs::read_to_string(&self.state_path) {
            Err(_) => Ok(()), // first run — no stored baseline yet
            Ok(stored) => {
                let stored = stored.trim().to_owned();
                if stored == current {
                    Ok(())
                } else {
                    Err(ConfigChanged {
                        stored,
                        current: current.to_owned(),
                    })
                }
            }
        }
    }

    /// Persist `fingerprint` as the new trusted baseline.
    pub fn trust(&self, fingerprint: &str) -> std::io::Result<()> {
        std::fs::write(&self.state_path, fingerprint)
    }

    /// Returns `true` if no fingerprint has been persisted yet (first run).
    pub fn is_first_run(&self) -> bool {
        !self.state_path.exists()
    }

    /// Path to the persisted fingerprint file (for operator instructions).
    pub fn path(&self) -> &Path {
        &self.state_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn tmp_dir() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    #[test]
    fn first_run_no_file_returns_ok() {
        let dir = tmp_dir();
        let guard = SettlementConfigGuard::new(dir.path());
        assert!(guard.check("abc123").is_ok());
    }

    #[test]
    fn matching_fingerprint_returns_ok() {
        let dir = tmp_dir();
        let guard = SettlementConfigGuard::new(dir.path());
        guard.trust("abc123").unwrap();
        assert!(guard.check("abc123").is_ok());
    }

    #[test]
    fn changed_fingerprint_returns_err() {
        let dir = tmp_dir();
        let guard = SettlementConfigGuard::new(dir.path());
        guard.trust("abc123").unwrap();
        let err = guard.check("def456").unwrap_err();
        assert_eq!(err.stored, "abc123");
        assert_eq!(err.current, "def456");
    }

    #[test]
    fn trust_overwrites_stored_fingerprint() {
        let dir = tmp_dir();
        let guard = SettlementConfigGuard::new(dir.path());
        guard.trust("first").unwrap();
        guard.trust("second").unwrap();
        let content = fs::read_to_string(guard.path()).unwrap();
        assert_eq!(content, "second");
    }

    #[test]
    fn path_points_to_state_dir() {
        let dir = tmp_dir();
        let guard = SettlementConfigGuard::new(dir.path());
        assert_eq!(
            guard.path(),
            dir.path().join("settlement_config.fingerprint")
        );
    }
}
