//! Helpers to read state JSON files from the URACE root directory (~/.urace/).

use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

// ── Financial summary types ────────────────────────────────────────────────────

/// Aggregated totals from `state/cost_journal.jsonl` (CostComparison entries).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CostTotals {
    /// Sum of `actual_usd` across all CostComparison records.
    pub total_actual_usd: f64,
    /// Sum of `direct_usd` (what direct API calls would have cost).
    pub total_direct_usd: f64,
    /// Mean of `net_savings_pct`; 0.0 when no records.
    pub avg_savings_pct: f64,
    /// Number of CostComparison records found.
    pub record_count: usize,
    /// `written_at` from the last journal entry, if any.
    pub last_at: Option<String>,
    /// True when every journal entry's `seq` field is strictly monotonically
    /// increasing from 0.  False signals journal tampering or corruption.
    pub seq_monotonic: bool,
    /// Tasks routed to a P2P peer (model == "p2p_borrow" entries).
    pub p2p_tasks_routed: u64,
    /// USD saved by P2P routing (sum of `direct_usd - actual_usd` for p2p_borrow entries).
    pub p2p_total_saving_usd: f64,
}

/// Aggregated totals from `state/credit.jsonl` (CREDIT/DEBIT entries).
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CreditTotals {
    /// Sum of all positive `amount_ucr` values (CREDIT entries).
    pub earned_ucr: i64,
    /// Sum of absolute values of negative `amount_ucr` entries (DEBIT entries).
    pub spent_ucr: i64,
    /// Net balance: `earned_ucr - spent_ucr`.
    pub net_ucr: i64,
    /// Number of CREDIT + DEBIT records found.
    pub record_count: usize,
    /// `written_at` from the last journal entry, if any.
    pub last_at: Option<String>,
    /// True when every journal entry's `seq` field is strictly monotonically
    /// increasing from 0.  False signals journal tampering or corruption.
    pub seq_monotonic: bool,
}

// ── Financial readers ──────────────────────────────────────────────────────────

/// Parse `state/cost_journal.jsonl` and return aggregate cost totals.
/// Never panics; returns zeroed `CostTotals` when the file is absent or corrupt.
pub fn read_cost_totals(root: &Path) -> CostTotals {
    let entries = read_jsonl_all(&root.join("state").join("cost_journal.jsonl"));

    let mut total_actual = 0.0_f64;
    let mut total_direct = 0.0_f64;
    let mut savings_sum = 0.0_f64;
    let mut savings_count = 0usize;
    let mut record_count = 0usize;
    let mut last_at: Option<String> = None;
    let mut seq_ok = true;
    let mut prev_seq: Option<i64> = None;
    let mut p2p_tasks_routed = 0u64;
    let mut p2p_total_saving_usd = 0.0_f64;

    for entry in &entries {
        if let Some(ts) = entry.get("written_at").and_then(|v| v.as_str()) {
            last_at = Some(ts.to_string());
        }
        // Seq monotonicity check across all entries (not just CostComparison).
        if let Some(seq) = entry.get("seq").and_then(|v| v.as_i64()) {
            if let Some(prev) = prev_seq {
                if seq != prev + 1 {
                    seq_ok = false;
                }
            } else if seq != 0 {
                seq_ok = false;
            }
            prev_seq = Some(seq);
        }
        if entry.get("kind").and_then(|v| v.as_str()) != Some("CostComparison") {
            continue;
        }
        if let Some(payload) = entry.get("payload") {
            record_count += 1;
            let is_p2p = payload.get("model").and_then(|v| v.as_str()) == Some("p2p_borrow");
            if let Some(v) = payload.get("actual_usd").and_then(|v| v.as_f64()) {
                total_actual += v;
            }
            if let Some(v) = payload.get("direct_usd").and_then(|v| v.as_f64()) {
                total_direct += v;
                if is_p2p {
                    let actual = payload
                        .get("actual_usd")
                        .and_then(|v| v.as_f64())
                        .unwrap_or(0.0);
                    p2p_total_saving_usd += (v - actual).max(0.0);
                }
            }
            if is_p2p {
                p2p_tasks_routed += 1;
            }
            if let Some(v) = payload.get("net_savings_pct").and_then(|v| v.as_f64()) {
                savings_sum += v;
                savings_count += 1;
            }
        }
    }

    CostTotals {
        total_actual_usd: total_actual,
        total_direct_usd: total_direct,
        avg_savings_pct: if savings_count > 0 {
            savings_sum / savings_count as f64
        } else {
            0.0
        },
        record_count,
        last_at,
        seq_monotonic: seq_ok,
        p2p_tasks_routed,
        p2p_total_saving_usd,
    }
}

/// Parse `state/credit.jsonl` and return aggregate UCR credit/debit totals.
/// Never panics; returns zeroed `CreditTotals` when the file is absent or corrupt.
pub fn read_credit_totals(root: &Path) -> CreditTotals {
    let entries = read_jsonl_all(&root.join("state").join("credit.jsonl"));

    let mut earned: i64 = 0;
    let mut spent: i64 = 0;
    let mut record_count = 0usize;
    let mut last_at: Option<String> = None;
    let mut seq_ok = true;
    let mut prev_seq: Option<i64> = None;

    for entry in &entries {
        if let Some(ts) = entry.get("written_at").and_then(|v| v.as_str()) {
            last_at = Some(ts.to_string());
        }
        // Seq monotonicity check across all entries (not just CREDIT/DEBIT).
        if let Some(seq) = entry.get("seq").and_then(|v| v.as_i64()) {
            if let Some(prev) = prev_seq {
                if seq != prev + 1 {
                    seq_ok = false;
                }
            } else if seq != 0 {
                seq_ok = false;
            }
            prev_seq = Some(seq);
        }
        let kind = entry.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        if kind != "CREDIT" && kind != "DEBIT" {
            continue;
        }
        if let Some(payload) = entry.get("payload") {
            if let Some(amount) = payload.get("amount_ucr").and_then(|v| v.as_i64()) {
                record_count += 1;
                if amount > 0 {
                    earned = earned.saturating_add(amount);
                } else {
                    spent = spent.saturating_add(amount.abs());
                }
            }
        }
    }

    CreditTotals {
        earned_ucr: earned,
        spent_ucr: spent,
        net_ucr: earned.saturating_sub(spent),
        record_count,
        last_at,
        seq_monotonic: seq_ok,
    }
}

// ── Time-series types ──────────────────────────────────────────────────────────

/// One point in the cost / savings time series (one CostComparison entry).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostPoint {
    /// `written_at` from the journal entry (Unix seconds as string).
    pub t: String,
    /// Actual USD cost of this call.
    pub actual_usd: f64,
    /// What the same call would have cost direct (baseline).
    pub direct_usd: f64,
    /// Net savings percentage for this call (0–100).
    pub savings_pct: f64,
    /// Cumulative actual USD spent up to and including this point.
    pub cum_actual_usd: f64,
    /// Cumulative savings (direct_usd sum − actual_usd sum) up to this point.
    pub cum_savings_usd: f64,
}

/// One point in the UCR ledger time series (one CREDIT or DEBIT entry).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LedgerPoint {
    /// `written_at` from the journal entry.
    pub t: String,
    /// Change in UCR for this event (positive = credit, negative = debit).
    pub delta_ucr: i64,
    /// Running UCR balance after this event.
    pub balance_ucr: i64,
    /// `delta_ucr / UNIT` for display.
    pub delta_unit: f64,
    /// `balance_ucr / UNIT` for display.
    pub balance_unit: f64,
}

const UCR_UNIT: i64 = urace_economics::UNIT as i64;

/// Read `state/cost_journal.jsonl` and return a time-ordered series of cost points.
///
/// `limit`: maximum number of trailing points to return (all points when 0).
/// Each point carries per-call values plus running cumulative totals.
pub fn read_cost_series(root: &Path, limit: usize) -> Vec<CostPoint> {
    let entries = read_jsonl_all(&root.join("state").join("cost_journal.jsonl"));

    let mut cum_actual = 0.0_f64;
    let mut cum_direct = 0.0_f64;
    let mut points: Vec<CostPoint> = Vec::with_capacity(entries.len());

    for entry in &entries {
        let t = match entry.get("written_at").and_then(|v| v.as_str()) {
            Some(s) => s.to_string(),
            None => continue,
        };
        if entry.get("kind").and_then(|v| v.as_str()) != Some("CostComparison") {
            continue;
        }
        let payload = match entry.get("payload") {
            Some(p) => p,
            None => continue,
        };
        let actual = payload
            .get("actual_usd")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let direct = payload
            .get("direct_usd")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        let savings = payload
            .get("net_savings_pct")
            .and_then(|v| v.as_f64())
            .unwrap_or(0.0);
        cum_actual += actual;
        cum_direct += direct;
        points.push(CostPoint {
            t,
            actual_usd: actual,
            direct_usd: direct,
            savings_pct: savings,
            cum_actual_usd: cum_actual,
            cum_savings_usd: (cum_direct - cum_actual).max(0.0),
        });
    }

    if limit > 0 && points.len() > limit {
        points.drain(..points.len() - limit);
    }
    points
}

/// Read `state/credit.jsonl` and return a time-ordered series of ledger balance points.
///
/// `limit`: maximum number of trailing points to return (all points when 0).
/// Each point carries the delta for that event and the running balance after it.
pub fn read_ledger_series(root: &Path, limit: usize) -> Vec<LedgerPoint> {
    let entries = read_jsonl_all(&root.join("state").join("credit.jsonl"));

    let mut balance: i64 = 0;
    let mut points: Vec<LedgerPoint> = Vec::with_capacity(entries.len());

    for entry in &entries {
        let t = match entry.get("written_at").and_then(|v| v.as_str()) {
            Some(s) => s.to_string(),
            None => continue,
        };
        let kind = entry.get("kind").and_then(|v| v.as_str()).unwrap_or("");
        if kind != "CREDIT" && kind != "DEBIT" {
            continue;
        }
        let delta = match entry
            .get("payload")
            .and_then(|p| p.get("amount_ucr"))
            .and_then(|v| v.as_i64())
        {
            Some(d) => d,
            None => continue,
        };
        balance = balance.saturating_add(delta);
        points.push(LedgerPoint {
            t,
            delta_ucr: delta,
            balance_ucr: balance,
            delta_unit: delta as f64 / UCR_UNIT as f64,
            balance_unit: balance as f64 / UCR_UNIT as f64,
        });
    }

    if limit > 0 && points.len() > limit {
        points.drain(..points.len() - limit);
    }
    points
}

// ── Internal helpers ───────────────────────────────────────────────────────────

/// Read all JSON lines from `path`; returns empty vec on any error.
fn read_jsonl_all(path: &Path) -> Vec<Value> {
    if !path.exists() {
        return vec![];
    }
    std::fs::read_to_string(path)
        .ok()
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect()
}

/// Read `<root>/state/state.json` and return its parsed JSON.
/// Returns an empty object if the file is missing or malformed.
pub fn read_state(root: &Path) -> Value {
    let p = root.join("state").join("state.json");
    if !p.exists() {
        return Value::Object(Default::default());
    }
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Object(Default::default()))
}

/// Read the last `n` JSON lines from a `.jsonl` file.
/// Returns an empty vec if the file is missing or unreadable.
pub fn read_jsonl_last_n(path: &Path, n: usize) -> Vec<Value> {
    if !path.exists() {
        return vec![];
    }
    std::fs::read_to_string(path)
        .ok()
        .unwrap_or_default()
        .lines()
        .filter(|l| !l.trim().is_empty())
        .filter_map(|l| serde_json::from_str(l).ok())
        .collect::<Vec<Value>>()
        .into_iter()
        .rev()
        .take(n)
        .rev()
        .collect()
}

/// Read `<root>/sources.json` (source registry snapshot written by the daemon).
pub fn read_sources_json(root: &Path) -> Value {
    let p = root.join("sources.json");
    if !p.exists() {
        return Value::Object(Default::default());
    }
    std::fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or(Value::Object(Default::default()))
}

/// Check whether the daemon PID file exists and the process is alive.
/// Returns `(running, pid_or_none)`.
pub fn daemon_status(root: &Path) -> (bool, Option<u32>) {
    let pid_path = root.join("daemon.pid");
    if !pid_path.exists() {
        return (false, None);
    }
    let pid_str = match std::fs::read_to_string(&pid_path) {
        Ok(s) => s,
        Err(_) => return (false, None),
    };
    let pid: u32 = match pid_str.trim().parse() {
        Ok(p) => p,
        Err(_) => return (false, None),
    };
    let running = process_exists(pid);
    (running, Some(pid))
}

/// Check if a process with the given PID exists.
/// On Unix, reads /proc/<pid> or uses kill(pid, 0).
/// On other platforms, conservatively returns false.
fn process_exists(pid: u32) -> bool {
    // On Linux /proc/<pid> is reliable and doesn't require kill(2)
    #[cfg(target_os = "linux")]
    {
        std::path::Path::new(&format!("/proc/{pid}")).exists()
    }
    #[cfg(all(unix, not(target_os = "linux")))]
    {
        // Use kill(pid, 0) via inline assembly-free extern C
        extern "C" {
            fn kill(__pid: i32, __sig: i32) -> i32;
        }
        unsafe { kill(pid as i32, 0) == 0 }
    }
    #[cfg(not(unix))]
    {
        let _ = pid;
        false
    }
}

// ── Tests ──────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod financial_tests {
    use super::*;
    use std::fs;
    use tempfile::tempdir;

    fn write_jsonl(path: &std::path::Path, lines: &[&str]) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, lines.join("\n")).unwrap();
    }

    #[test]
    fn read_cost_totals_missing_file_returns_zero() {
        let dir = tempdir().unwrap();
        let totals = read_cost_totals(dir.path());
        assert_eq!(totals.record_count, 0);
        assert_eq!(totals.total_actual_usd, 0.0);
        // Empty file has no seq entries — seq check trivially passes.
        assert!(totals.seq_monotonic);
    }

    #[test]
    fn read_cost_totals_aggregates_comparison_entries() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("cost_journal.jsonl"),
            &[
                r#"{"seq":0,"kind":"CostComparison","payload":{"actual_usd":0.001,"direct_usd":0.005,"net_savings_pct":80.0},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":1,"kind":"CostComparison","payload":{"actual_usd":0.002,"direct_usd":0.004,"net_savings_pct":50.0},"hmac":"x","written_at":"2000"}"#,
                r#"{"seq":2,"kind":"MintSignal","payload":{},"hmac":"x","written_at":"3000"}"#,
            ],
        );
        let t = read_cost_totals(dir.path());
        assert_eq!(t.record_count, 2);
        assert!((t.total_actual_usd - 0.003).abs() < 1e-9);
        assert!((t.total_direct_usd - 0.009).abs() < 1e-9);
        assert!((t.avg_savings_pct - 65.0).abs() < 1e-9);
        assert_eq!(t.last_at.as_deref(), Some("3000"));
        assert!(t.seq_monotonic, "seq 0,1,2 should be monotonic");
    }

    #[test]
    fn read_cost_totals_seq_gap_detected() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("cost_journal.jsonl"),
            &[
                r#"{"seq":0,"kind":"CostComparison","payload":{"actual_usd":0.001,"direct_usd":0.002,"net_savings_pct":50.0},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":2,"kind":"CostComparison","payload":{"actual_usd":0.001,"direct_usd":0.002,"net_savings_pct":50.0},"hmac":"x","written_at":"2000"}"#,
            ],
        );
        let t = read_cost_totals(dir.path());
        assert!(
            !t.seq_monotonic,
            "gap from seq 0 to seq 2 should fail monotonic check"
        );
    }

    #[test]
    fn read_credit_totals_missing_file_returns_zero() {
        let dir = tempdir().unwrap();
        let totals = read_credit_totals(dir.path());
        assert_eq!(totals.record_count, 0);
        assert_eq!(totals.earned_ucr, 0);
        assert_eq!(totals.net_ucr, 0);
        assert!(totals.seq_monotonic);
    }

    #[test]
    fn read_credit_totals_sums_credits_and_debits() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("credit.jsonl"),
            &[
                r#"{"seq":0,"kind":"CREDIT","payload":{"peer_id":"p1","amount_ucr":100000000},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":1,"kind":"CREDIT","payload":{"peer_id":"p1","amount_ucr":50000000},"hmac":"x","written_at":"2000"}"#,
                r#"{"seq":2,"kind":"DEBIT","payload":{"peer_id":"p1","amount_ucr":-30000000},"hmac":"x","written_at":"3000"}"#,
                r#"{"seq":3,"kind":"EpochAnchorEvent","payload":{},"hmac":"x","written_at":"4000"}"#,
            ],
        );
        let t = read_credit_totals(dir.path());
        assert_eq!(t.record_count, 3);
        assert_eq!(t.earned_ucr, 150_000_000);
        assert_eq!(t.spent_ucr, 30_000_000);
        assert_eq!(t.net_ucr, 120_000_000);
        assert_eq!(t.last_at.as_deref(), Some("4000"));
        assert!(t.seq_monotonic, "seq 0,1,2,3 should be monotonic");
    }

    #[test]
    fn read_credit_totals_seq_gap_detected() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("credit.jsonl"),
            &[
                r#"{"seq":0,"kind":"CREDIT","payload":{"peer_id":"p1","amount_ucr":100000000},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":5,"kind":"CREDIT","payload":{"peer_id":"p1","amount_ucr":50000000},"hmac":"x","written_at":"2000"}"#,
            ],
        );
        let t = read_credit_totals(dir.path());
        assert!(!t.seq_monotonic, "gap from seq 0 to seq 5 should fail");
    }

    #[test]
    fn read_cost_series_builds_cumulative_totals() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("cost_journal.jsonl"),
            &[
                r#"{"seq":0,"kind":"CostComparison","payload":{"actual_usd":0.001,"direct_usd":0.004,"net_savings_pct":75.0},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":1,"kind":"CostComparison","payload":{"actual_usd":0.002,"direct_usd":0.006,"net_savings_pct":66.6},"hmac":"x","written_at":"2000"}"#,
                r#"{"seq":2,"kind":"EpochAnchorEvent","payload":{},"hmac":"x","written_at":"2500"}"#,
                r#"{"seq":3,"kind":"CostComparison","payload":{"actual_usd":0.003,"direct_usd":0.009,"net_savings_pct":66.6},"hmac":"x","written_at":"3000"}"#,
            ],
        );
        let series = read_cost_series(dir.path(), 0);
        assert_eq!(series.len(), 3);
        // Cumulative actual at last point: 0.001 + 0.002 + 0.003 = 0.006
        assert!((series[2].cum_actual_usd - 0.006).abs() < 1e-9);
        // Cumulative savings: (0.004+0.006+0.009) - 0.006 = 0.019 - 0.006 = 0.013
        assert!((series[2].cum_savings_usd - 0.013).abs() < 1e-9);
        assert_eq!(series[0].t, "1000");
        assert_eq!(series[2].t, "3000");
    }

    #[test]
    fn read_cost_series_limit_returns_trailing_points() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("cost_journal.jsonl"),
            &[
                r#"{"seq":0,"kind":"CostComparison","payload":{"actual_usd":0.001,"direct_usd":0.002,"net_savings_pct":50.0},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":1,"kind":"CostComparison","payload":{"actual_usd":0.001,"direct_usd":0.002,"net_savings_pct":50.0},"hmac":"x","written_at":"2000"}"#,
                r#"{"seq":2,"kind":"CostComparison","payload":{"actual_usd":0.001,"direct_usd":0.002,"net_savings_pct":50.0},"hmac":"x","written_at":"3000"}"#,
            ],
        );
        let series = read_cost_series(dir.path(), 2);
        assert_eq!(series.len(), 2);
        // Last 2 points: t=2000 and t=3000.
        assert_eq!(series[0].t, "2000");
        assert_eq!(series[1].t, "3000");
    }

    #[test]
    fn read_ledger_series_builds_running_balance() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("credit.jsonl"),
            &[
                r#"{"seq":0,"kind":"CREDIT","payload":{"amount_ucr":100000000},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":1,"kind":"CREDIT","payload":{"amount_ucr":50000000},"hmac":"x","written_at":"2000"}"#,
                r#"{"seq":2,"kind":"EpochAnchorEvent","payload":{},"hmac":"x","written_at":"2500"}"#,
                r#"{"seq":3,"kind":"DEBIT","payload":{"amount_ucr":-30000000},"hmac":"x","written_at":"3000"}"#,
            ],
        );
        let series = read_ledger_series(dir.path(), 0);
        assert_eq!(series.len(), 3);
        assert_eq!(series[0].balance_ucr, 100_000_000);
        assert_eq!(series[1].balance_ucr, 150_000_000);
        assert_eq!(series[2].balance_ucr, 120_000_000);
        assert_eq!(series[2].delta_ucr, -30_000_000);
        // balance_unit = 120_000_000 / 100_000_000 = 1.2
        assert!((series[2].balance_unit - 1.2).abs() < 1e-9);
    }

    #[test]
    fn read_ledger_series_limit_returns_trailing_points() {
        let dir = tempdir().unwrap();
        write_jsonl(
            &dir.path().join("state").join("credit.jsonl"),
            &[
                r#"{"seq":0,"kind":"CREDIT","payload":{"amount_ucr":100000000},"hmac":"x","written_at":"1000"}"#,
                r#"{"seq":1,"kind":"CREDIT","payload":{"amount_ucr":100000000},"hmac":"x","written_at":"2000"}"#,
                r#"{"seq":2,"kind":"CREDIT","payload":{"amount_ucr":100000000},"hmac":"x","written_at":"3000"}"#,
            ],
        );
        let series = read_ledger_series(dir.path(), 1);
        assert_eq!(series.len(), 1);
        assert_eq!(series[0].t, "3000");
    }

    #[test]
    fn read_cost_series_missing_file_returns_empty() {
        let dir = tempdir().unwrap();
        assert!(read_cost_series(dir.path(), 0).is_empty());
    }

    #[test]
    fn read_ledger_series_missing_file_returns_empty() {
        let dir = tempdir().unwrap();
        assert!(read_ledger_series(dir.path(), 0).is_empty());
    }

    #[test]
    fn read_jsonl_all_skips_corrupt_lines() {
        let dir = tempdir().unwrap();
        let path = dir.path().join("test.jsonl");
        fs::write(&path, "{\"k\":1}\nnot-json\n{\"k\":2}\n").unwrap();
        let entries = read_jsonl_all(&path);
        assert_eq!(entries.len(), 2);
    }
}
