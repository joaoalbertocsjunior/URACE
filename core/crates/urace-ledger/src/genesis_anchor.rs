//! Phase 4.1 — External genesis anchor for append-only journals.
//!
//! When a journal is first written, its genesis HMAC (the HMAC of seq=0) is
//! persisted to `state/genesis.anchor`. On subsequent startups the guard
//! compares the live journal's genesis HMAC against the anchor.
//!
//! A mismatch means the journal was deleted and restarted — either a legitimate
//! state wipe (operator must delete the anchor and restart) or an attack.
//! An absent anchor with a non-empty journal emits a warning but does not block.

use std::path::{Path, PathBuf};

/// Signals that the journal was restarted (genesis HMAC mismatch).
#[derive(Debug)]
pub struct GenesisChanged {
    pub stored: String,
    pub current: String,
}

impl std::fmt::Display for GenesisChanged {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "genesis anchor mismatch: stored={}, current={}",
            &self.stored[..8.min(self.stored.len())],
            &self.current[..8.min(self.current.len())],
        )
    }
}

/// Guards a single journal's genesis HMAC across daemon restarts.
pub struct GenesisAnchorGuard {
    anchor_path: PathBuf,
}

impl GenesisAnchorGuard {
    pub fn new(anchor_path: impl Into<PathBuf>) -> Self {
        GenesisAnchorGuard {
            anchor_path: anchor_path.into(),
        }
    }

    /// Derive the conventional anchor path for a given journal path.
    ///
    /// E.g. `state/credit.jsonl` → `state/credit.genesis.anchor`
    pub fn for_journal(journal_path: &Path) -> Self {
        let anchor = journal_path.with_extension("genesis.anchor");
        GenesisAnchorGuard::new(anchor)
    }

    /// Returns `true` if no anchor file exists (first time this journal is opened).
    pub fn is_first_run(&self) -> bool {
        !self.anchor_path.exists()
    }

    /// Compare `current_hmac` against the stored anchor.
    ///
    /// - `Ok(())` — first run (no stored anchor) or HMAC matches.
    /// - `Err(GenesisChanged)` — HMAC changed; journal was likely wiped and restarted.
    pub fn check(&self, current_hmac: &str) -> Result<(), GenesisChanged> {
        match std::fs::read_to_string(&self.anchor_path) {
            Err(_) => Ok(()), // first run
            Ok(stored) => {
                let stored = stored.trim().to_owned();
                if stored == current_hmac {
                    Ok(())
                } else {
                    Err(GenesisChanged {
                        stored,
                        current: current_hmac.to_owned(),
                    })
                }
            }
        }
    }

    /// Persist `hmac` as the trusted genesis anchor.
    pub fn save(&self, hmac: &str) -> std::io::Result<()> {
        std::fs::write(&self.anchor_path, hmac)
    }

    pub fn path(&self) -> &Path {
        &self.anchor_path
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_run_returns_ok() {
        let dir = tempfile::tempdir().unwrap();
        let guard = GenesisAnchorGuard::new(dir.path().join("credit.genesis.anchor"));
        assert!(guard.is_first_run());
        assert!(guard.check("abc").is_ok());
    }

    #[test]
    fn matching_hmac_returns_ok() {
        let dir = tempfile::tempdir().unwrap();
        let guard = GenesisAnchorGuard::new(dir.path().join("credit.genesis.anchor"));
        guard.save("abc123").unwrap();
        assert!(guard.check("abc123").is_ok());
    }

    #[test]
    fn changed_hmac_returns_err() {
        let dir = tempfile::tempdir().unwrap();
        let guard = GenesisAnchorGuard::new(dir.path().join("credit.genesis.anchor"));
        guard.save("abc123").unwrap();
        let err = guard.check("def456").unwrap_err();
        assert_eq!(err.stored, "abc123");
        assert_eq!(err.current, "def456");
    }

    #[test]
    fn for_journal_derives_anchor_path() {
        let guard = GenesisAnchorGuard::for_journal(Path::new("state/credit.jsonl"));
        assert_eq!(guard.path(), Path::new("state/credit.genesis.anchor"));
    }
}
