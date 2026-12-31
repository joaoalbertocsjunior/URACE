//! Phase 11 — spec version pin + canonical hash.
//!
//! At CSL 1.0 finalisation the spec tree is frozen. This module computes the
//! canonical hash over every normative file under `docs/spec/` and exposes
//! the pinned semver from `docs/spec/VERSION`. A CI test asserts that the
//! on-disk tree still hashes to the pinned value — any edit to a spec file
//! after finalisation MUST ship with a matching version bump + new
//! canonical hash commit.
//!
//! Hash input discipline:
//! - Walk files sorted by relative path (deterministic).
//! - Hash `<utf8 relative-path>\0<utf8 file-bytes>\0` per file.
//! - Skip files whose name begins with `.` (editor swap, .DS_Store, etc.).
//! - Skip the `VERSION` file itself so a pure version bump produces a
//!   predictable hash delta (= new VERSION line only).
//! - Only files under `docs/spec/` with extension `.md`, `.proto`, or no
//!   extension (e.g. VERSION) are considered normative.

use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};
use thiserror::Error;

/// Status of the specification tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SpecStatus {
    /// `VERSION` file contains `DRAFT`; clauses are mutable.
    Draft,
    /// `VERSION` file contains a concrete semver (e.g. `1.0.0`). Clauses
    /// are frozen; edits require a version bump.
    Final(String),
}

/// Errors from the spec version / hash helpers.
#[derive(Debug, Error)]
pub enum SpecVersionError {
    /// I/O failure while reading a normative file.
    #[error("spec-tree io error: {0}")]
    Io(#[from] std::io::Error),
    /// `VERSION` file is missing.
    #[error("missing docs/spec/VERSION")]
    VersionFileMissing,
    /// `VERSION` file is empty or whitespace only.
    #[error("empty docs/spec/VERSION")]
    EmptyVersion,
    /// The on-disk canonical hash does not match the expected pin.
    #[error("spec canonical hash mismatch: expected {expected}, got {actual}")]
    HashMismatch { expected: String, actual: String },
}

/// Read `docs/spec/VERSION` and return the parsed status.
pub fn read_spec_status(spec_root: &Path) -> Result<SpecStatus, SpecVersionError> {
    let path = spec_root.join("VERSION");
    if !path.exists() {
        return Err(SpecVersionError::VersionFileMissing);
    }
    let raw = std::fs::read_to_string(&path)?;
    let line = raw.trim();
    if line.is_empty() {
        return Err(SpecVersionError::EmptyVersion);
    }
    if line.eq_ignore_ascii_case("DRAFT") {
        Ok(SpecStatus::Draft)
    } else {
        Ok(SpecStatus::Final(line.to_string()))
    }
}

/// Compute the canonical SHA-256 over every normative file under `spec_root`,
/// in the discipline documented at the top of this module.
pub fn canonical_hash(spec_root: &Path) -> Result<String, SpecVersionError> {
    let files = enumerate_normative(spec_root)?;
    let mut hasher = Sha256::new();
    for (rel, path) in files {
        hasher.update(rel.as_bytes());
        hasher.update(b"\0");
        let bytes = std::fs::read(&path)?;
        hasher.update(&bytes);
        hasher.update(b"\0");
    }
    let digest = hasher.finalize();
    Ok(hex::encode(digest))
}

fn enumerate_normative(root: &Path) -> Result<Vec<(String, PathBuf)>, SpecVersionError> {
    let mut out = Vec::new();
    walk(root, root, &mut out)?;
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

fn walk(root: &Path, dir: &Path, out: &mut Vec<(String, PathBuf)>) -> Result<(), SpecVersionError> {
    if !dir.is_dir() {
        return Ok(());
    }
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let fname = match path.file_name().and_then(|s| s.to_str()) {
            Some(n) => n.to_string(),
            None => continue,
        };
        if fname.starts_with('.') {
            continue;
        }
        if path.is_dir() {
            walk(root, &path, out)?;
            continue;
        }
        // Skip VERSION itself so a pure version-bump edit has a predictable
        // hash-delta scope.
        if fname == "VERSION" {
            continue;
        }
        // Skip CLAUDE.md / AGENTS.md — operator docs, not normative.
        if fname == "CLAUDE.md" || fname == "AGENTS.md" {
            continue;
        }
        let keep = match path.extension().and_then(|e| e.to_str()) {
            Some("md") | Some("proto") => true,
            _ => false,
        };
        if !keep {
            continue;
        }
        let rel = path
            .strip_prefix(root)
            .ok()
            .and_then(|p| p.to_str())
            .map(|s| s.replace('\\', "/"))
            .unwrap_or_else(|| fname.clone());
        out.push((rel, path));
    }
    Ok(())
}

/// Verify the on-disk spec tree still hashes to `expected`. Used by the
/// Phase 11 CI gate after finalisation — once CSL 1.0 ships, the expected
/// hash is baked in and every edit must bump it deliberately.
pub fn verify_canonical_hash(spec_root: &Path, expected: &str) -> Result<(), SpecVersionError> {
    let actual = canonical_hash(spec_root)?;
    if actual != expected {
        return Err(SpecVersionError::HashMismatch {
            expected: expected.to_string(),
            actual,
        });
    }
    Ok(())
}

/// Pinned hash for CSL 1.0 — `None` until Phase 11 governance sign-off
/// flips the switch. Until then the CI gate only asserts the hash is
/// stable across two reads, not that it equals a frozen target.
pub const PINNED_CANONICAL_HASH: Option<&str> = None;

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp_spec_tree() -> tempdir_like::TempDir {
        let dir = tempdir_like::create();
        std::fs::write(dir.path().join("VERSION"), "DRAFT\n").unwrap();
        std::fs::write(dir.path().join("00-overview.md"), "# spec\n").unwrap();
        std::fs::create_dir_all(dir.path().join("wire")).unwrap();
        std::fs::write(
            dir.path().join("wire/executor.proto"),
            "syntax = \"proto3\";\n",
        )
        .unwrap();
        dir
    }

    #[test]
    fn read_spec_status_detects_draft() {
        let tmp = tmp_spec_tree();
        let status = read_spec_status(tmp.path()).unwrap();
        assert_eq!(status, SpecStatus::Draft);
    }

    #[test]
    fn read_spec_status_detects_semver() {
        let tmp = tmp_spec_tree();
        std::fs::write(tmp.path().join("VERSION"), "1.0.0\n").unwrap();
        let status = read_spec_status(tmp.path()).unwrap();
        assert!(matches!(status, SpecStatus::Final(ref v) if v == "1.0.0"));
    }

    #[test]
    fn read_spec_status_rejects_missing() {
        let tmp = tempdir_like::create();
        let err = read_spec_status(tmp.path()).unwrap_err();
        assert!(matches!(err, SpecVersionError::VersionFileMissing));
    }

    #[test]
    fn read_spec_status_rejects_empty() {
        let tmp = tempdir_like::create();
        std::fs::write(tmp.path().join("VERSION"), "   \n").unwrap();
        let err = read_spec_status(tmp.path()).unwrap_err();
        assert!(matches!(err, SpecVersionError::EmptyVersion));
    }

    #[test]
    fn canonical_hash_is_deterministic() {
        let tmp = tmp_spec_tree();
        let h1 = canonical_hash(tmp.path()).unwrap();
        let h2 = canonical_hash(tmp.path()).unwrap();
        assert_eq!(h1, h2);
        // SHA-256 hex = 64 chars.
        assert_eq!(h1.len(), 64);
    }

    #[test]
    fn canonical_hash_changes_when_normative_file_edited() {
        let tmp = tmp_spec_tree();
        let before = canonical_hash(tmp.path()).unwrap();
        std::fs::write(tmp.path().join("00-overview.md"), "# spec edited\n").unwrap();
        let after = canonical_hash(tmp.path()).unwrap();
        assert_ne!(before, after);
    }

    #[test]
    fn canonical_hash_ignores_version_file_edits() {
        let tmp = tmp_spec_tree();
        let before = canonical_hash(tmp.path()).unwrap();
        std::fs::write(tmp.path().join("VERSION"), "1.0.0\n").unwrap();
        let after = canonical_hash(tmp.path()).unwrap();
        assert_eq!(
            before, after,
            "canonical hash must be stable across pure VERSION edits"
        );
    }

    #[test]
    fn canonical_hash_ignores_dotfiles() {
        let tmp = tmp_spec_tree();
        let before = canonical_hash(tmp.path()).unwrap();
        std::fs::write(tmp.path().join(".DS_Store"), "garbage").unwrap();
        let after = canonical_hash(tmp.path()).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn canonical_hash_ignores_claude_md() {
        let tmp = tmp_spec_tree();
        let before = canonical_hash(tmp.path()).unwrap();
        std::fs::write(tmp.path().join("CLAUDE.md"), "operator notes").unwrap();
        let after = canonical_hash(tmp.path()).unwrap();
        assert_eq!(before, after);
    }

    #[test]
    fn verify_canonical_hash_succeeds_on_match() {
        let tmp = tmp_spec_tree();
        let h = canonical_hash(tmp.path()).unwrap();
        verify_canonical_hash(tmp.path(), &h).unwrap();
    }

    #[test]
    fn verify_canonical_hash_errors_on_mismatch() {
        let tmp = tmp_spec_tree();
        let err = verify_canonical_hash(tmp.path(), "0".repeat(64).as_str()).unwrap_err();
        assert!(matches!(err, SpecVersionError::HashMismatch { .. }));
    }

    #[test]
    fn pinned_hash_is_none_before_csl_1_0() {
        assert!(
            PINNED_CANONICAL_HASH.is_none(),
            "PINNED_CANONICAL_HASH must stay None until Phase 11 governance sign-off"
        );
    }

    // Minimal `tempdir`-like helper to avoid pulling a dev-dep; this crate
    // ships no_std-ish discipline and already carries `std::env::temp_dir`
    // access via the platform.
    mod tempdir_like {
        use std::path::{Path, PathBuf};
        use std::sync::atomic::{AtomicU64, Ordering};

        static COUNTER: AtomicU64 = AtomicU64::new(0);

        pub struct TempDir {
            path: PathBuf,
        }

        impl TempDir {
            pub fn path(&self) -> &Path {
                &self.path
            }
        }

        impl Drop for TempDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.path);
            }
        }

        pub fn create() -> TempDir {
            let n = COUNTER.fetch_add(1, Ordering::SeqCst);
            let pid = std::process::id();
            let nanos = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos())
                .unwrap_or_default();
            let path = std::env::temp_dir().join(format!("urace-spec-test-{pid}-{nanos}-{n}"));
            std::fs::create_dir_all(&path).expect("create tempdir");
            TempDir { path }
        }
    }
}
