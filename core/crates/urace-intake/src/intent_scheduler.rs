//! Phase 0d.13 — Deterministic IntentScheduler for cross-intent conflicts.
//!
//! When the splitter emits N admitted intents, the executor still needs a safe
//! dispatch order. Two intents that both write the same ledger row cannot run
//! concurrently; a read may run alongside other reads but not alongside a
//! conflicting write. This module turns per-intent resource locks into a
//! *wave* schedule: a deterministic `Vec<Vec<usize>>` where each wave's
//! intents may run in parallel and no two waves' intents share a resource.
//!
//! The algorithm is a greedy left-pack:
//!
//!   for each intent in input order:
//!     place it in the lowest-indexed wave that admits its locks
//!     (no exclusive on a resource already locked; no shared on an
//!     exclusive-locked resource; otherwise OK)
//!
//! This is deterministic, O(N × W × L) where W = wave count and L = max locks
//! per intent, and produces a minimum-wave schedule for the specific input
//! order — exactly what the pipeline needs.

use crate::goal_spec::GoalSpec;
use crate::verb_catalog::{spec as v1_spec, VerbClass, VerbId};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LockMode {
    Shared,
    Exclusive,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ResourceLock {
    pub resource: String,
    pub mode: LockMode,
}

#[derive(Debug, thiserror::Error, PartialEq, Clone)]
pub enum SchedulerError {
    #[error("lock count mismatch: intents={intents} lock_sets={lock_sets}")]
    LockCountMismatch { intents: usize, lock_sets: usize },
    #[error("intent {intent_index} requests exclusive and shared on '{resource}'")]
    ConflictingSelfLocks {
        intent_index: usize,
        resource: String,
    },
    #[error("intent {intent_index} requests duplicate exclusive on '{resource}'")]
    DuplicateExclusive {
        intent_index: usize,
        resource: String,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub struct Schedule {
    pub waves: Vec<Vec<usize>>,
}

impl Schedule {
    pub fn wave_count(&self) -> usize {
        self.waves.len()
    }

    pub fn total_intents(&self) -> usize {
        self.waves.iter().map(|w| w.len()).sum()
    }

    /// Flatten the schedule into an execution order: wave 0 first, then wave 1, etc.
    pub fn flatten(&self) -> Vec<usize> {
        self.waves.iter().flatten().copied().collect()
    }
}

/// Core API: schedule intents into waves. The `locks` vector must have one
/// entry per intent, in the same order.
pub fn schedule(
    intents: &[GoalSpec],
    locks: &[Vec<ResourceLock>],
) -> Result<Schedule, SchedulerError> {
    if locks.len() != intents.len() {
        return Err(SchedulerError::LockCountMismatch {
            intents: intents.len(),
            lock_sets: locks.len(),
        });
    }

    // Validate every intent's own lock list first (fail-closed before scheduling).
    for (idx, set) in locks.iter().enumerate() {
        let mut saw: BTreeMap<&str, LockMode> = BTreeMap::new();
        for l in set {
            if let Some(existing) = saw.get(l.resource.as_str()) {
                if *existing != l.mode {
                    return Err(SchedulerError::ConflictingSelfLocks {
                        intent_index: idx,
                        resource: l.resource.clone(),
                    });
                }
                if *existing == LockMode::Exclusive {
                    return Err(SchedulerError::DuplicateExclusive {
                        intent_index: idx,
                        resource: l.resource.clone(),
                    });
                }
            }
            saw.insert(l.resource.as_str(), l.mode);
        }
    }

    // Per-wave state.
    let mut wave_exclusive: Vec<BTreeSet<String>> = Vec::new();
    let mut wave_shared: Vec<BTreeSet<String>> = Vec::new();
    let mut waves: Vec<Vec<usize>> = Vec::new();

    for (idx, set) in locks.iter().enumerate() {
        let mut placed = false;
        for w in 0..waves.len() {
            if wave_admits(&wave_exclusive[w], &wave_shared[w], set) {
                for l in set {
                    match l.mode {
                        LockMode::Exclusive => {
                            wave_exclusive[w].insert(l.resource.clone());
                        }
                        LockMode::Shared => {
                            wave_shared[w].insert(l.resource.clone());
                        }
                    }
                }
                waves[w].push(idx);
                placed = true;
                break;
            }
        }
        if !placed {
            let mut excl = BTreeSet::new();
            let mut shar = BTreeSet::new();
            for l in set {
                match l.mode {
                    LockMode::Exclusive => {
                        excl.insert(l.resource.clone());
                    }
                    LockMode::Shared => {
                        shar.insert(l.resource.clone());
                    }
                }
            }
            wave_exclusive.push(excl);
            wave_shared.push(shar);
            waves.push(vec![idx]);
        }
    }

    Ok(Schedule { waves })
}

fn wave_admits(
    wave_excl: &BTreeSet<String>,
    wave_shar: &BTreeSet<String>,
    want: &[ResourceLock],
) -> bool {
    for l in want {
        match l.mode {
            LockMode::Exclusive => {
                if wave_excl.contains(&l.resource) || wave_shar.contains(&l.resource) {
                    return false;
                }
            }
            LockMode::Shared => {
                if wave_excl.contains(&l.resource) {
                    return false;
                }
            }
        }
    }
    true
}

/// Derive a default lock set from a GoalSpec: read verbs take Shared, write
/// verbs take Exclusive, on the `{owner_crate}::{target}` key. Extension verbs
/// receive a conservative Exclusive on an `extension::N` key.
pub fn default_locks_for(goal: &GoalSpec) -> Vec<ResourceLock> {
    let resource = resource_key(goal);
    let mode = match v1_spec(goal.verb) {
        Some(s) => match s.class {
            VerbClass::Read => LockMode::Shared,
            VerbClass::WriteReversible | VerbClass::WriteIrreversible => LockMode::Exclusive,
        },
        None => LockMode::Exclusive,
    };
    vec![ResourceLock { resource, mode }]
}

fn resource_key(goal: &GoalSpec) -> String {
    let owner = match v1_spec(goal.verb) {
        Some(s) => s.owner_crate.to_string(),
        None => match goal.verb {
            VerbId::Extension(n) => format!("extension-{n}"),
            _ => "unknown".into(),
        },
    };
    let target = goal
        .args
        .get("target")
        .or_else(|| goal.args.get("token"))
        .or_else(|| goal.args.get("feature"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| "*".into());
    format!("{owner}::{target}")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::goal_spec::GOAL_SPEC_VERSION;
    use crate::verb_catalog::catalog_v1_hash;

    fn goal(verb: VerbId, target: &str) -> GoalSpec {
        let mut args = BTreeMap::new();
        args.insert("target".into(), serde_json::Value::String(target.into()));
        GoalSpec {
            goal_spec_version: GOAL_SPEC_VERSION,
            catalog_hash: hex::encode(catalog_v1_hash()),
            verb,
            scope: "implementation".into(),
            title: "t".into(),
            reason: None,
            args,
            confirm_token: Some("tok".into()),
            nonce: hex::encode([1u8; 16]),
            epoch: 0,
        }
    }

    fn excl(r: &str) -> ResourceLock {
        ResourceLock {
            resource: r.into(),
            mode: LockMode::Exclusive,
        }
    }

    fn shar(r: &str) -> ResourceLock {
        ResourceLock {
            resource: r.into(),
            mode: LockMode::Shared,
        }
    }

    #[test]
    fn two_shared_reads_share_one_wave() {
        let g = [
            goal(VerbId::AuthorityResolve, "X"),
            goal(VerbId::AuthorityResolve, "X"),
        ];
        let l = vec![vec![shar("ledger::X")], vec![shar("ledger::X")]];
        let s = schedule(&g, &l).expect("ok");
        assert_eq!(s.wave_count(), 1);
        assert_eq!(s.waves[0].len(), 2);
    }

    #[test]
    fn two_exclusive_same_resource_split_waves() {
        let g = [
            goal(VerbId::LedgerTokenMint, "X"),
            goal(VerbId::LedgerTokenMint, "X"),
        ];
        let l = vec![vec![excl("ledger::X")], vec![excl("ledger::X")]];
        let s = schedule(&g, &l).expect("ok");
        assert_eq!(s.wave_count(), 2);
    }

    #[test]
    fn exclusive_blocks_concurrent_shared() {
        let g = [
            goal(VerbId::LedgerTokenMint, "X"),
            goal(VerbId::AuthorityResolve, "X"),
        ];
        let l = vec![vec![excl("ledger::X")], vec![shar("ledger::X")]];
        let s = schedule(&g, &l).expect("ok");
        assert_eq!(s.wave_count(), 2);
    }

    #[test]
    fn disjoint_resources_pack_together() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
            goal(VerbId::LedgerTokenMint, "C"),
        ];
        let l = vec![
            vec![excl("ledger::A")],
            vec![excl("ledger::B")],
            vec![excl("ledger::C")],
        ];
        let s = schedule(&g, &l).expect("ok");
        assert_eq!(s.wave_count(), 1);
        assert_eq!(s.waves[0], vec![0, 1, 2]);
    }

    #[test]
    fn lock_count_mismatch_rejected() {
        let g = [goal(VerbId::AuthorityResolve, "X")];
        let err = schedule(&g, &[]).unwrap_err();
        assert_eq!(
            err,
            SchedulerError::LockCountMismatch {
                intents: 1,
                lock_sets: 0
            }
        );
    }

    #[test]
    fn conflicting_self_locks_rejected() {
        let g = [goal(VerbId::LedgerTokenMint, "X")];
        let l = vec![vec![excl("ledger::X"), shar("ledger::X")]];
        let err = schedule(&g, &l).unwrap_err();
        assert!(matches!(err, SchedulerError::ConflictingSelfLocks { .. }));
    }

    #[test]
    fn duplicate_self_exclusive_rejected() {
        let g = [goal(VerbId::LedgerTokenMint, "X")];
        let l = vec![vec![excl("ledger::X"), excl("ledger::X")]];
        let err = schedule(&g, &l).unwrap_err();
        assert!(matches!(err, SchedulerError::DuplicateExclusive { .. }));
    }

    #[test]
    fn default_locks_shared_for_reads() {
        let g = goal(VerbId::AuthorityResolve, "X");
        let l = default_locks_for(&g);
        assert_eq!(l.len(), 1);
        assert_eq!(l[0].mode, LockMode::Shared);
        assert!(l[0].resource.contains("urace-authority"));
        assert!(l[0].resource.ends_with("::X"));
    }

    #[test]
    fn default_locks_exclusive_for_writes() {
        let g = goal(VerbId::LedgerTokenMint, "UCR");
        let l = default_locks_for(&g);
        assert_eq!(l[0].mode, LockMode::Exclusive);
        assert!(l[0].resource.starts_with("urace-ledger::"));
    }

    #[test]
    fn flatten_preserves_wave_order() {
        let g = [
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "A"),
            goal(VerbId::LedgerTokenMint, "B"),
        ];
        let l = vec![
            vec![excl("ledger::A")],
            vec![excl("ledger::A")],
            vec![excl("ledger::B")],
        ];
        let s = schedule(&g, &l).expect("ok");
        let f = s.flatten();
        assert_eq!(f.len(), 3);
        // Wave 0 holds {0, 2} (both pack), wave 1 holds {1}.
        assert_eq!(s.waves[0], vec![0, 2]);
        assert_eq!(s.waves[1], vec![1]);
    }

    #[test]
    fn empty_input_yields_empty_schedule() {
        let s = schedule(&[], &[]).expect("ok");
        assert_eq!(s.wave_count(), 0);
        assert_eq!(s.total_intents(), 0);
    }
}
