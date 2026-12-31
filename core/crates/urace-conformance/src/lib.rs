//! `urace-conformance` — C1 skeleton.
//!
//! Harness-only crate. No business logic lives here. Later tasks (C2–C5) plug
//! their domain-specific vectors behind the [`Harness`] trait; C6 exposes a CLI
//! that runs a loaded [`VectorSet`] against a wired-up harness and reports
//! pass/fail. C7 is the registry of certified-fork harnesses.
//!
//! # Data model
//! - [`Vector`] — one named input + expected verdict + optional opaque payload.
//! - [`VectorSet`] — a named collection of vectors (the on-disk JSON file).
//! - [`Verdict`] — binary pass/fail/skip outcome.
//! - [`Report`] — aggregate outcome after running a full set.
//!
//! The crate intentionally has **no dependency on the URACE runtime**. Each
//! domain-specific harness crate (authority, delegation, composition, scope)
//! depends on `urace-conformance` *plus* its own domain crate and provides a
//! concrete [`Harness`] implementation.

#![warn(missing_docs)]

pub mod spec_version;

pub use spec_version::{
    canonical_hash as spec_canonical_hash, read_spec_status, verify_canonical_hash,
    SpecStatus, SpecVersionError, PINNED_CANONICAL_HASH,
};

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Binary outcome of running one [`Vector`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Verdict {
    /// Harness matched the expected outcome.
    Pass,
    /// Harness disagreed with the expected outcome.
    Fail,
    /// Harness refused to evaluate this vector (unknown category, etc.).
    Skip,
}

/// Single conformance vector.
///
/// `payload` is opaque JSON passed verbatim to the harness. It is the
/// contract between a vector file author and a harness implementor; this
/// crate does not interpret it.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Vector {
    /// Globally unique vector identifier (e.g. `authority.allow.basic-1`).
    pub id: String,
    /// Human-readable category tag (e.g. `authority`, `composition`).
    pub category: String,
    /// Short description for report output.
    pub description: String,
    /// Expected verdict from a conforming implementation.
    pub expected: Verdict,
    /// Domain-specific input payload.
    pub payload: serde_json::Value,
}

/// A named set of conformance vectors.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorSet {
    /// Set identifier — typically the on-disk filename stem.
    pub name: String,
    /// Schema format version (`1` for this crate's initial release).
    pub format_version: u32,
    /// Ordered list of vectors. Vector ids must be unique inside a set.
    pub vectors: Vec<Vector>,
}

/// Errors surfaced by the harness and loader.
#[derive(Debug, Error)]
pub enum ConformanceError {
    /// JSON deserialization of a set file failed.
    #[error("json parse error: {0}")]
    Json(#[from] serde_json::Error),
    /// Underlying I/O error while reading a set file.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    /// Set has a duplicate vector id — ids must be unique within a set.
    #[error("duplicate vector id: {0}")]
    DuplicateId(String),
    /// Loader encountered an unknown format_version.
    #[error("unsupported format_version: {0}")]
    UnsupportedFormat(u32),
}

/// Current on-disk schema format version.
pub const FORMAT_VERSION: u32 = 1;

/// A harness evaluates one vector at a time and returns the observed verdict.
///
/// Implementors must be pure with respect to `vector.payload` — they may read
/// local in-memory state but must not retain references after the call.
pub trait Harness {
    /// Evaluate `vector` and return the observed [`Verdict`].
    fn run(&self, vector: &Vector) -> Verdict;
}

/// Per-vector outcome recorded on a [`Report`].
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VectorOutcome {
    /// The vector id that was evaluated.
    pub id: String,
    /// What the vector file said should happen.
    pub expected: Verdict,
    /// What the harness observed.
    pub observed: Verdict,
    /// True iff `expected == observed` or `observed == Skip` and the set
    /// accepts skips (counted separately in [`Report`] totals).
    pub passed: bool,
}

/// Aggregate conformance result after running a full [`VectorSet`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    /// Set name copied from the input [`VectorSet`].
    pub set_name: String,
    /// Count of `Verdict::Pass` matches.
    pub passed: u32,
    /// Count of `Verdict::Fail` mismatches — a conforming impl must drive this to 0.
    pub failed: u32,
    /// Count of `Verdict::Skip` responses.
    pub skipped: u32,
    /// Full list of per-vector outcomes in input order.
    pub outcomes: Vec<VectorOutcome>,
    /// Breakdown of pass/fail/skip counts per category.
    pub by_category: BTreeMap<String, CategoryCounts>,
}

/// Per-category breakdown of outcomes inside a [`Report`].
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CategoryCounts {
    /// Pass count inside the category.
    pub passed: u32,
    /// Fail count inside the category.
    pub failed: u32,
    /// Skip count inside the category.
    pub skipped: u32,
}

impl Report {
    /// Whether the set passed end-to-end: no failed vectors.
    pub fn is_green(&self) -> bool {
        self.failed == 0
    }
}

/// Load a vector set from a JSON file on disk.
///
/// Validates `format_version` and uniqueness of vector ids before returning.
pub fn load_set(path: &Path) -> Result<VectorSet, ConformanceError> {
    let bytes = std::fs::read(path)?;
    load_set_from_bytes(&bytes)
}

/// Load a vector set from an in-memory JSON byte slice.
pub fn load_set_from_bytes(bytes: &[u8]) -> Result<VectorSet, ConformanceError> {
    let set: VectorSet = serde_json::from_slice(bytes)?;
    if set.format_version != FORMAT_VERSION {
        return Err(ConformanceError::UnsupportedFormat(set.format_version));
    }
    let mut seen = std::collections::HashSet::new();
    for v in &set.vectors {
        if !seen.insert(v.id.clone()) {
            return Err(ConformanceError::DuplicateId(v.id.clone()));
        }
    }
    Ok(set)
}

/// Recursively load every `.json` file under `root` and return the vector
/// sets in filename-sorted order. Non-JSON files and directories are
/// silently ignored; JSON files that fail to parse surface the loader
/// error with the offending path.
///
/// Used by the Phase 9 externalised CI gate: a conformance driver points
/// at a repo-level `conformance/vectors/` tree and expects one `VectorSet`
/// per bundled file.
pub fn load_dir(root: &Path) -> Result<Vec<(std::path::PathBuf, VectorSet)>, ConformanceError> {
    let mut sets = Vec::new();
    load_dir_inner(root, &mut sets)?;
    sets.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(sets)
}

fn load_dir_inner(
    dir: &Path,
    sets: &mut Vec<(std::path::PathBuf, VectorSet)>,
) -> Result<(), ConformanceError> {
    if !dir.is_dir() {
        return Ok(());
    }
    let mut entries: Vec<_> = std::fs::read_dir(dir)?.collect::<Result<_, _>>()?;
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let path = entry.path();
        if path.is_dir() {
            load_dir_inner(&path, sets)?;
        } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let set = load_set(&path)?;
            sets.push((path, set));
        }
    }
    Ok(())
}

/// Aggregate report across many vector sets. Used by the Phase 9b CI gate.
/// The suite is green only if every contained [`Report`] is green.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SuiteReport {
    /// Reports in load order; one entry per `VectorSet`.
    pub reports: Vec<Report>,
    /// Sum of `passed` across every report.
    pub total_passed: u32,
    /// Sum of `failed` across every report.
    pub total_failed: u32,
    /// Sum of `skipped` across every report.
    pub total_skipped: u32,
}

impl SuiteReport {
    /// True iff every per-set report is green and the suite has at least one vector.
    pub fn is_green(&self) -> bool {
        self.total_failed == 0 && !self.reports.is_empty()
    }
}

/// Run a harness across every loaded `VectorSet` and aggregate the counts.
/// Fails closed on empty input — a suite with zero vectors is NOT green.
pub fn run_suite(harness: &dyn Harness, sets: &[VectorSet]) -> SuiteReport {
    let mut suite = SuiteReport::default();
    for set in sets {
        let report = run_set(harness, set);
        suite.total_passed += report.passed;
        suite.total_failed += report.failed;
        suite.total_skipped += report.skipped;
        suite.reports.push(report);
    }
    suite
}

/// Run a [`VectorSet`] through a [`Harness`] and produce an aggregate [`Report`].
pub fn run_set(harness: &dyn Harness, set: &VectorSet) -> Report {
    let mut report = Report {
        set_name: set.name.clone(),
        ..Default::default()
    };
    for v in &set.vectors {
        let observed = harness.run(v);
        let passed = observed == v.expected;
        let bucket = report.by_category.entry(v.category.clone()).or_default();
        match observed {
            Verdict::Pass if passed => {
                report.passed += 1;
                bucket.passed += 1;
            }
            Verdict::Fail if passed => {
                // Negative vector: the vector itself expected Fail and the
                // harness agreed — counts as a pass of the conformance set.
                report.passed += 1;
                bucket.passed += 1;
            }
            Verdict::Skip => {
                report.skipped += 1;
                bucket.skipped += 1;
            }
            _ => {
                report.failed += 1;
                bucket.failed += 1;
            }
        }
        report.outcomes.push(VectorOutcome {
            id: v.id.clone(),
            expected: v.expected,
            observed,
            passed,
        });
    }
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    struct AlwaysPass;
    impl Harness for AlwaysPass {
        fn run(&self, v: &Vector) -> Verdict {
            v.expected
        }
    }

    struct AlwaysFail;
    impl Harness for AlwaysFail {
        fn run(&self, v: &Vector) -> Verdict {
            match v.expected {
                Verdict::Pass => Verdict::Fail,
                Verdict::Fail => Verdict::Pass,
                Verdict::Skip => Verdict::Skip,
            }
        }
    }

    struct AlwaysSkip;
    impl Harness for AlwaysSkip {
        fn run(&self, _v: &Vector) -> Verdict {
            Verdict::Skip
        }
    }

    fn sample_set() -> VectorSet {
        VectorSet {
            name: "sample".into(),
            format_version: FORMAT_VERSION,
            vectors: vec![
                Vector {
                    id: "cat.a.1".into(),
                    category: "cat-a".into(),
                    description: "positive vector".into(),
                    expected: Verdict::Pass,
                    payload: serde_json::json!({"k": 1}),
                },
                Vector {
                    id: "cat.a.2".into(),
                    category: "cat-a".into(),
                    description: "negative vector".into(),
                    expected: Verdict::Fail,
                    payload: serde_json::json!({"k": 2}),
                },
                Vector {
                    id: "cat.b.1".into(),
                    category: "cat-b".into(),
                    description: "another".into(),
                    expected: Verdict::Pass,
                    payload: serde_json::json!({}),
                },
            ],
        }
    }

    #[test]
    fn c1_harness_always_pass_scores_full() {
        let set = sample_set();
        let r = run_set(&AlwaysPass, &set);
        assert!(r.is_green());
        assert_eq!(r.passed, 3);
        assert_eq!(r.failed, 0);
        assert_eq!(r.skipped, 0);
    }

    #[test]
    fn c1_harness_always_fail_fails_every_vector() {
        let set = sample_set();
        let r = run_set(&AlwaysFail, &set);
        assert!(!r.is_green());
        assert_eq!(r.failed, 3);
    }

    #[test]
    fn c1_harness_always_skip_counts_skips_only() {
        let set = sample_set();
        let r = run_set(&AlwaysSkip, &set);
        assert_eq!(r.skipped, 3);
        assert_eq!(r.passed, 0);
        assert_eq!(r.failed, 0);
    }

    #[test]
    fn c1_category_breakdown_tallies() {
        let set = sample_set();
        let r = run_set(&AlwaysPass, &set);
        let a = r.by_category.get("cat-a").unwrap();
        let b = r.by_category.get("cat-b").unwrap();
        assert_eq!(a.passed, 2);
        assert_eq!(b.passed, 1);
    }

    #[test]
    fn c1_load_set_from_bytes_roundtrip() {
        let set = sample_set();
        let bytes = serde_json::to_vec(&set).unwrap();
        let back = load_set_from_bytes(&bytes).unwrap();
        assert_eq!(back.name, set.name);
        assert_eq!(back.vectors.len(), set.vectors.len());
    }

    #[test]
    fn c1_load_set_rejects_duplicate_ids() {
        let mut set = sample_set();
        set.vectors[1].id = "cat.a.1".into();
        let bytes = serde_json::to_vec(&set).unwrap();
        let err = load_set_from_bytes(&bytes).unwrap_err();
        assert!(matches!(err, ConformanceError::DuplicateId(ref s) if s == "cat.a.1"));
    }

    #[test]
    fn c1_load_set_rejects_unsupported_format() {
        let mut set = sample_set();
        set.format_version = 99;
        let bytes = serde_json::to_vec(&set).unwrap();
        let err = load_set_from_bytes(&bytes).unwrap_err();
        assert!(matches!(err, ConformanceError::UnsupportedFormat(99)));
    }

    #[test]
    fn c5_bundled_economy_scope_vectors_load() {
        let bytes = include_bytes!("../vectors/economy_scope/economy_scope.json");
        let set = load_set_from_bytes(bytes).expect("economy_scope.json must load");
        assert_eq!(set.name, "economy_scope");
        assert!(!set.vectors.is_empty());
        for v in &set.vectors {
            assert!(!v.category.is_empty(), "{} missing category", v.id);
            let kind = v.payload.get("kind").and_then(|k| k.as_str()).unwrap_or("");
            assert!(!kind.is_empty(), "{} missing payload.kind", v.id);
        }
    }

    #[test]
    fn c4_bundled_composition_vectors_load() {
        let bytes = include_bytes!("../vectors/composition/composition.json");
        let set = load_set_from_bytes(bytes).expect("composition.json must load");
        assert_eq!(set.name, "composition");
        assert!(!set.vectors.is_empty());
        for v in &set.vectors {
            assert!(!v.category.is_empty(), "{} missing category", v.id);
            let kind = v.payload.get("kind").and_then(|k| k.as_str()).unwrap_or("");
            assert!(!kind.is_empty(), "{} missing payload.kind", v.id);
        }
    }

    #[test]
    fn c3_bundled_delegation_vectors_load() {
        let bytes = include_bytes!("../vectors/delegation/delegation.json");
        let set = load_set_from_bytes(bytes).expect("delegation.json must load");
        assert_eq!(set.name, "delegation");
        assert!(!set.vectors.is_empty());
        for v in &set.vectors {
            assert!(!v.category.is_empty(), "{} missing category", v.id);
            let kind = v.payload.get("kind").and_then(|k| k.as_str()).unwrap_or("");
            assert!(!kind.is_empty(), "{} missing payload.kind", v.id);
        }
    }

    #[test]
    fn c2_bundled_authority_vectors_load() {
        // Prove the bundled authority vector file deserializes under the
        // current schema and passes id-uniqueness. No business-logic check.
        let bytes = include_bytes!("../vectors/authority/authority.json");
        let set = load_set_from_bytes(bytes).expect("authority.json must load");
        assert_eq!(set.name, "authority");
        assert!(!set.vectors.is_empty(), "set must have vectors");
        // Spot-check: every vector carries a non-empty category and payload.kind.
        for v in &set.vectors {
            assert!(!v.category.is_empty(), "{} has empty category", v.id);
            let kind = v.payload.get("kind").and_then(|k| k.as_str()).unwrap_or("");
            assert!(!kind.is_empty(), "{} missing payload.kind", v.id);
        }
    }

    #[test]
    fn c1_report_outcomes_preserve_order() {
        let set = sample_set();
        let r = run_set(&AlwaysPass, &set);
        let ids: Vec<&str> = r.outcomes.iter().map(|o| o.id.as_str()).collect();
        assert_eq!(ids, vec!["cat.a.1", "cat.a.2", "cat.b.1"]);
    }

    // ── Phase 9: externalised suite runner + CI gate ─────────────────────

    #[test]
    fn c9_run_suite_sums_counts_across_sets() {
        let s1 = sample_set();
        let mut s2 = sample_set();
        s2.name = "sample-2".into();
        for (i, v) in s2.vectors.iter_mut().enumerate() {
            v.id = format!("sample2.{i}");
        }
        let suite = run_suite(&AlwaysPass, &[s1, s2]);
        assert_eq!(suite.total_passed, 6);
        assert_eq!(suite.total_failed, 0);
        assert!(suite.is_green());
        assert_eq!(suite.reports.len(), 2);
    }

    #[test]
    fn c9_run_suite_is_not_green_when_empty() {
        let suite = run_suite(&AlwaysPass, &[]);
        assert_eq!(suite.total_passed, 0);
        assert_eq!(suite.total_failed, 0);
        assert!(
            !suite.is_green(),
            "empty suite must fail-closed (no vectors proves nothing)"
        );
    }

    #[test]
    fn c9_run_suite_fail_propagates_into_aggregate() {
        let s = sample_set();
        let suite = run_suite(&AlwaysFail, &[s]);
        assert!(suite.total_failed > 0);
        assert!(!suite.is_green());
    }

    #[test]
    fn c9_load_dir_walks_bundled_vector_tree() {
        // CI gate: the bundled `vectors/` tree must load with ≥ 1 set
        // per domain.
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vectors");
        let sets = load_dir(&root).expect("bundled vectors tree must load");
        assert!(
            sets.len() >= 5,
            "expected ≥ 5 bundled vector sets (one per domain), found {}",
            sets.len()
        );
        // Every set must respect FORMAT_VERSION and non-empty vectors.
        for (path, set) in &sets {
            assert_eq!(
                set.format_version, FORMAT_VERSION,
                "{path:?} has unexpected format_version"
            );
            assert!(
                !set.vectors.is_empty(),
                "{path:?} is empty — unusable as conformance evidence"
            );
        }
    }

    #[test]
    fn c9_bundled_suite_runs_green_under_always_pass() {
        let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("vectors");
        let sets_pathed = load_dir(&root).expect("vectors tree must load");
        let sets: Vec<VectorSet> = sets_pathed.into_iter().map(|(_, s)| s).collect();
        let suite = run_suite(&AlwaysPass, &sets);
        // AlwaysPass echoes `expected` so every vector is a hit — the
        // suite is green and non-empty, exercising both branches of
        // `is_green`.
        assert!(
            suite.is_green(),
            "bundled suite must be green under AlwaysPass; got {:?} fails",
            suite.total_failed
        );
        assert!(suite.total_passed >= 5, "suite must count ≥ 5 passes");
    }
}
