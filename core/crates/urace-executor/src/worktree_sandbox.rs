//! A4 — Disposable git-worktree sandbox per executor dispatch.
//!
//! Each dispatch runs in a fresh `git worktree` created under
//! `.urace/sandboxes/`. On reject or breach the worktree is discarded via
//! `git worktree remove --force`, leaving HEAD untouched.
//!
//! # Invariants
//! - Sandbox writes never land on the main working tree unless explicitly
//!   promoted via `promote_to()`.
//! - Authority gate still fires before any dispatch enters the sandbox;
//!   spatial isolation does not substitute for authority enforcement.
//! - Concurrent sandboxes from the same HEAD do not interfere — each uses a
//!   unique UUID-named directory.

use std::path::{Path, PathBuf};
use std::process::Command;

/// Error type for worktree sandbox operations.
#[derive(Debug, thiserror::Error)]
pub enum SandboxError {
    #[error("git worktree add failed: {0}")]
    Add(String),
    #[error("git worktree remove failed: {0}")]
    Remove(String),
    #[error("git cherry-pick failed: {0}")]
    Promote(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
}

/// A disposable git worktree for a single executor dispatch.
pub struct WorktreeSandbox {
    /// Absolute path to the sandbox worktree root.
    pub root: PathBuf,
    /// Repository root (the main worktree).
    repo: PathBuf,
}

impl WorktreeSandbox {
    /// Create a new detached worktree under `<repo>/.urace/sandboxes/<uuid>/`.
    ///
    /// The worktree starts at HEAD. Any changes inside the sandbox are invisible
    /// to the main working tree until `promote_to()` is called.
    pub fn new_from_head(repo: &Path) -> Result<Self, SandboxError> {
        let sandbox_dir = repo.join(".urace").join("sandboxes");
        std::fs::create_dir_all(&sandbox_dir)?;

        let name = format!("urace-sbx-{}", uuid_v4());
        let worktree_path = sandbox_dir.join(&name);

        let status = Command::new("git")
            .args([
                "worktree",
                "add",
                "--detach",
                worktree_path.to_str().unwrap_or(&name),
            ])
            .current_dir(repo)
            .status()
            .map_err(|e| SandboxError::Add(e.to_string()))?;

        if !status.success() {
            return Err(SandboxError::Add(format!(
                "git worktree add exited with {}",
                status
            )));
        }

        Ok(Self {
            root: worktree_path,
            repo: repo.to_path_buf(),
        })
    }

    /// Discard this sandbox, removing all uncommitted changes in it.
    ///
    /// Uses `git worktree remove --force` so the directory is removed even
    /// if it has uncommitted modifications.
    pub fn discard(self) -> Result<(), SandboxError> {
        let status = Command::new("git")
            .args([
                "worktree",
                "remove",
                "--force",
                self.root.to_str().unwrap_or(""),
            ])
            .current_dir(&self.repo)
            .status()
            .map_err(|e| SandboxError::Remove(e.to_string()))?;

        if !status.success() {
            return Err(SandboxError::Remove(format!(
                "git worktree remove exited with {}",
                status
            )));
        }
        Ok(())
    }

    /// Commit all staged changes inside the sandbox to a new branch
    /// `target_branch`, then discard the sandbox.
    ///
    /// This is the "accept path": the sandbox's work lands on `target_branch`
    /// while the sandbox itself is cleaned up.
    pub fn promote_to(self, target_branch: &str) -> Result<(), SandboxError> {
        // Stage everything and commit inside the sandbox.
        Command::new("git")
            .args(["add", "-A"])
            .current_dir(&self.root)
            .status()
            .map_err(|e| SandboxError::Promote(e.to_string()))?;

        let status = Command::new("git")
            .args([
                "commit",
                "--allow-empty",
                "-m",
                &format!("urace: sandbox promotion to {target_branch}"),
            ])
            .current_dir(&self.root)
            .status()
            .map_err(|e| SandboxError::Promote(e.to_string()))?;

        if !status.success() {
            return Err(SandboxError::Promote("sandbox commit failed".into()));
        }

        // Capture the commit hash created in the sandbox.
        let hash_out = Command::new("git")
            .args(["rev-parse", "HEAD"])
            .current_dir(&self.root)
            .output()
            .map_err(|e| SandboxError::Promote(e.to_string()))?;
        let commit_hash = String::from_utf8_lossy(&hash_out.stdout).trim().to_string();

        // Ensure the target branch exists in the main repo.
        Command::new("git")
            .args(["branch", "--force", target_branch, "HEAD"])
            .current_dir(&self.repo)
            .status()
            .map_err(|e| SandboxError::Promote(e.to_string()))?;

        // Cherry-pick sandbox commit onto target branch.
        Command::new("git")
            .args(["checkout", target_branch])
            .current_dir(&self.repo)
            .status()
            .map_err(|e| SandboxError::Promote(e.to_string()))?;

        let cp_status = Command::new("git")
            .args(["cherry-pick", &commit_hash])
            .current_dir(&self.repo)
            .status()
            .map_err(|e| SandboxError::Promote(e.to_string()))?;

        if !cp_status.success() {
            return Err(SandboxError::Promote(
                "cherry-pick onto target branch failed".into(),
            ));
        }

        self.discard()
    }
}

/// Minimal UUID v4 generator that avoids a uuid dep in this crate.
/// Uses /dev/urandom on Unix, falls back to timestamp-based ID.
fn uuid_v4() -> String {
    use std::time::{SystemTime, UNIX_EPOCH};
    // Best-effort random bytes from /dev/urandom.
    #[cfg(unix)]
    {
        if let Ok(mut f) = std::fs::File::open("/dev/urandom") {
            use std::io::Read;
            let mut buf = [0u8; 16];
            if f.read_exact(&mut buf).is_ok() {
                buf[6] = (buf[6] & 0x0f) | 0x40; // version 4
                buf[8] = (buf[8] & 0x3f) | 0x80; // variant 1
                return format!(
                    "{:02x}{:02x}{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}-{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
                    buf[0], buf[1], buf[2], buf[3],
                    buf[4], buf[5],
                    buf[6], buf[7],
                    buf[8], buf[9],
                    buf[10], buf[11], buf[12], buf[13], buf[14], buf[15]
                );
            }
        }
    }
    // Fallback: timestamp + pid.
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos())
        .unwrap_or(0);
    format!("{:032x}", ts)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn repo_root() -> PathBuf {
        // Walk up from this file to find the git root.
        let manifest = env!("CARGO_MANIFEST_DIR");
        Path::new(manifest)
            .ancestors()
            .find(|p| p.join(".git").exists())
            .unwrap_or_else(|| Path::new(manifest))
            .to_path_buf()
    }

    #[test]
    fn uuid_v4_is_unique() {
        let a = uuid_v4();
        let b = uuid_v4();
        assert_ne!(a, b);
        assert!(!a.is_empty());
    }

    #[test]
    fn new_sandbox_creates_directory() {
        let repo = repo_root();
        let sb = WorktreeSandbox::new_from_head(&repo);
        match sb {
            Ok(sb) => {
                assert!(sb.root.exists(), "sandbox directory should exist");
                sb.discard().ok();
            }
            Err(e) => {
                // May fail in CI if git not available; mark as skipped.
                eprintln!("skipped (git unavailable): {e}");
            }
        }
    }

    #[test]
    fn discard_removes_sandbox_directory() {
        let repo = repo_root();
        let sb = match WorktreeSandbox::new_from_head(&repo) {
            Ok(s) => s,
            Err(_) => return, // skip if git not available
        };
        let path = sb.root.clone();
        assert!(path.exists());
        sb.discard().ok();
        assert!(
            !path.exists(),
            "sandbox directory should be gone after discard"
        );
    }
}
