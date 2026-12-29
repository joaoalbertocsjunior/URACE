//! Handler for `urace conformance run` (C6).
//!
//! Plumbing only. Loads a [`VectorSet`](urace_conformance::VectorSet) from a
//! file, a directory (every `*.json`), or the bundled defaults, feeds each set
//! through a [`StubHarness`] that currently returns [`Verdict::Skip`] for every
//! vector, prints the aggregate report, optionally writes JSON to `--out`, and
//! exits non-zero when any vector failed (or, under `--strict`, when any was
//! skipped).
//!
//! C7 will replace [`StubHarness`] with a registry that dispatches each
//! category to a wired-in domain harness. Keeping the harness trivial here
//! avoids pulling `urace-authority`/`-exchange`/etc. transitively through the
//! CLI before the registry exists.

use std::path::{Path, PathBuf};

use anyhow::Context as _;
use urace_conformance::{load_set, run_set, Harness, Report, Vector, VectorSet, Verdict};

use crate::cli::ConformanceRunArgs;

/// Placeholder harness returning [`Verdict::Skip`] for every vector.
pub struct StubHarness;

impl Harness for StubHarness {
    fn run(&self, _vector: &Vector) -> Verdict {
        Verdict::Skip
    }
}

/// Bundled vector sets, embedded at compile time so `urace conformance run`
/// works without a filesystem copy of the `vectors/` directory.
///
/// The authoritative source lives at `core/crates/urace-conformance/vectors/`;
/// these `include_bytes!` paths pull directly from there.
fn bundled_sets() -> anyhow::Result<Vec<VectorSet>> {
    let raws: [(&str, &[u8]); 4] = [
        (
            "authority",
            include_bytes!("../../urace-conformance/vectors/authority/authority.json"),
        ),
        (
            "delegation",
            include_bytes!("../../urace-conformance/vectors/delegation/delegation.json"),
        ),
        (
            "composition",
            include_bytes!("../../urace-conformance/vectors/composition/composition.json"),
        ),
        (
            "economy_scope",
            include_bytes!("../../urace-conformance/vectors/economy_scope/economy_scope.json"),
        ),
    ];
    raws.into_iter()
        .map(|(name, bytes)| {
            urace_conformance::load_set_from_bytes(bytes)
                .with_context(|| format!("failed to load bundled set `{name}`"))
        })
        .collect()
}

/// Resolve `--vectors` into one or more [`VectorSet`]s.
///
/// - `None` → bundled sets.
/// - `Some(file)` → single set from that file.
/// - `Some(dir)` → every `*.json` file inside, sorted lexicographically.
fn resolve_sets(vectors: Option<&Path>) -> anyhow::Result<Vec<VectorSet>> {
    let Some(path) = vectors else {
        return bundled_sets();
    };
    if path.is_file() {
        let set = load_set(path).with_context(|| format!("failed to load {}", path.display()))?;
        return Ok(vec![set]);
    }
    if path.is_dir() {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(path)
            .with_context(|| format!("failed to read dir {}", path.display()))?
            .filter_map(Result::ok)
            .map(|e| e.path())
            .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("json"))
            .collect();
        entries.sort();
        let mut sets = Vec::with_capacity(entries.len());
        for file in entries {
            let set =
                load_set(&file).with_context(|| format!("failed to load {}", file.display()))?;
            sets.push(set);
        }
        if sets.is_empty() {
            anyhow::bail!("no *.json vector files found in {}", path.display());
        }
        return Ok(sets);
    }
    anyhow::bail!("vectors path not found: {}", path.display());
}

/// Render a single report as a short human-readable table on stdout.
fn print_report_table(r: &Report) {
    let total = r.passed + r.failed + r.skipped;
    println!(
        "set={} total={} pass={} fail={} skip={}",
        r.set_name, total, r.passed, r.failed, r.skipped
    );
    for (cat, counts) in &r.by_category {
        println!(
            "  [{}] pass={} fail={} skip={}",
            cat, counts.passed, counts.failed, counts.skipped
        );
    }
    for o in &r.outcomes {
        if !o.passed && o.observed != Verdict::Skip {
            println!(
                "  FAIL {} expected={:?} observed={:?}",
                o.id, o.expected, o.observed
            );
        }
    }
}

/// Entry point for `urace conformance run`.
pub async fn handle_run(args: ConformanceRunArgs, json: bool) -> anyhow::Result<()> {
    let sets = resolve_sets(args.vectors.as_deref())?;
    let harness = StubHarness;

    let mut reports: Vec<Report> = Vec::with_capacity(sets.len());
    for set in &sets {
        reports.push(run_set(&harness, set));
    }

    if json {
        let payload = serde_json::json!({ "reports": reports });
        println!("{}", serde_json::to_string_pretty(&payload)?);
    } else {
        for r in &reports {
            print_report_table(r);
        }
    }

    if let Some(out) = &args.out {
        if let Some(parent) = out.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)
                    .with_context(|| format!("failed to create parent dir {}", parent.display()))?;
            }
        }
        let payload = serde_json::json!({ "reports": reports });
        std::fs::write(out, serde_json::to_vec_pretty(&payload)?)
            .with_context(|| format!("failed to write {}", out.display()))?;
    }

    let any_fail = reports.iter().any(|r| !r.is_green());
    let any_skip = reports.iter().any(|r| r.skipped > 0);
    if any_fail {
        anyhow::bail!("conformance run failed: at least one vector failed");
    }
    if args.strict && any_skip {
        anyhow::bail!("conformance run strict-failed: at least one vector was skipped");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn c6_bundled_sets_load_cleanly() {
        let sets = bundled_sets().expect("bundled sets must load");
        assert_eq!(sets.len(), 4);
        let names: Vec<&str> = sets.iter().map(|s| s.name.as_str()).collect();
        assert!(names.contains(&"authority"));
        assert!(names.contains(&"delegation"));
        assert!(names.contains(&"composition"));
        assert!(names.contains(&"economy_scope"));
    }

    #[test]
    fn c6_stub_harness_skips_all_vectors() {
        let sets = bundled_sets().unwrap();
        let h = StubHarness;
        for set in &sets {
            let r = run_set(&h, set);
            assert!(r.is_green(), "set `{}` must have no failures", set.name);
            assert_eq!(r.passed, 0, "set `{}`: stub cannot pass vectors", set.name);
            assert_eq!(
                r.skipped as usize,
                set.vectors.len(),
                "set `{}`: every vector must be Skip",
                set.name
            );
        }
    }

    #[test]
    fn c6_resolve_sets_bundled_default() {
        let got = resolve_sets(None).unwrap();
        assert_eq!(got.len(), 4);
    }

    #[test]
    fn c6_resolve_sets_single_file() {
        use std::io::Write as _;
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("tiny.json");
        let bytes = include_bytes!("../../urace-conformance/vectors/authority/authority.json");
        std::fs::File::create(&path)
            .unwrap()
            .write_all(bytes)
            .unwrap();
        let got = resolve_sets(Some(&path)).unwrap();
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].name, "authority");
    }

    #[test]
    fn c6_resolve_sets_directory() {
        use std::io::Write as _;
        let dir = tempfile::TempDir::new().unwrap();
        for (file, bytes) in [
            (
                "a.json",
                include_bytes!("../../urace-conformance/vectors/authority/authority.json")
                    .as_slice(),
            ),
            (
                "b.json",
                include_bytes!("../../urace-conformance/vectors/composition/composition.json")
                    .as_slice(),
            ),
        ] {
            let p = dir.path().join(file);
            std::fs::File::create(&p).unwrap().write_all(bytes).unwrap();
        }
        let got = resolve_sets(Some(dir.path())).unwrap();
        assert_eq!(got.len(), 2);
    }

    #[test]
    fn c6_resolve_sets_missing_path_errors() {
        let err =
            resolve_sets(Some(Path::new("/nonexistent/path/does/not/exist.json"))).unwrap_err();
        let msg = format!("{err}");
        assert!(msg.contains("not found"), "got: {msg}");
    }

    #[tokio::test]
    async fn c6_handle_run_succeeds_on_bundled_with_default_flags() {
        let args = ConformanceRunArgs {
            vectors: None,
            out: None,
            strict: false,
        };
        handle_run(args, true)
            .await
            .expect("stub run must succeed (all skip)");
    }

    #[tokio::test]
    async fn c6_handle_run_strict_fails_on_skips() {
        let args = ConformanceRunArgs {
            vectors: None,
            out: None,
            strict: true,
        };
        let err = handle_run(args, true).await.unwrap_err();
        assert!(format!("{err}").contains("strict-failed"), "got: {err}");
    }

    #[tokio::test]
    async fn c6_handle_run_writes_out_file() {
        let dir = tempfile::TempDir::new().unwrap();
        let out = dir.path().join("report.json");
        let args = ConformanceRunArgs {
            vectors: None,
            out: Some(out.clone()),
            strict: false,
        };
        handle_run(args, true).await.unwrap();
        let bytes = std::fs::read(&out).unwrap();
        let v: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert!(v.get("reports").and_then(|r| r.as_array()).is_some());
    }
}
