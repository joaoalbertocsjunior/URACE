//! Consumption-side reputation ledger — surprise-weighted (A5).
//!
//! Earns reputation for *consuming* (borrowing, surfacing, validating) a feature.
//! Weight is `1 / (1 + consumers_before)`: the first consumer earns the full base
//! amount; late consumers earn a diminishing fraction. This incentivizes
//! surfacing novel high-quality features rather than crowding popular ones.
//!
//! F1 — structural rep split: `rep_meta` and `rep_required` live in separate
//! typed maps inside `LedgerState`. A read targeting one scope cannot
//! silently fall through to the other; F2 non-transferability and F4
//! bidirectional isolation ride on this structural guarantee.

use std::collections::{HashMap, HashSet};

use parking_lot::RwLock;
use serde::{Deserialize, Serialize};
use urace_types::EconomyScope;

/// Base reputation granted to the very first consumer. Later consumers earn
/// `BASE / (1 + consumers_before)`.
pub const CONSUMPTION_REP_BASE: f64 = 1.0;

#[derive(Debug, thiserror::Error)]
pub enum ConsumptionRepError {
    #[error("empty user_id")]
    EmptyUser,
    #[error("empty feature_id")]
    EmptyFeature,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
struct LedgerState {
    /// user_id → rep earned on the MetaOnly rail (free). Separate from
    /// `rep_required` so a cross-scope read is a compile-time wrong lookup.
    #[serde(default)]
    rep_meta: HashMap<String, f64>,
    /// user_id → rep earned on the Required rail (paid).
    #[serde(default)]
    rep_required: HashMap<String, f64>,
    /// feature_id → set of users who already consumed it (for surprise weight).
    /// Shared across rails because the surprise weight is a per-feature count,
    /// not a per-rail count — re-consuming the same feature on the other rail
    /// still earns 0.
    consumers: HashMap<String, HashSet<String>>,
    /// Legacy nested map `user → scope_tag → rep`. Kept only to load older
    /// snapshots; new writes land in `rep_meta` / `rep_required`.
    #[serde(default, skip_serializing_if = "HashMap::is_empty")]
    totals: HashMap<String, HashMap<String, f64>>,
}

impl LedgerState {
    /// Fold any legacy nested totals into the typed maps. Call after deserialize.
    fn migrate_legacy(&mut self) {
        if self.totals.is_empty() {
            return;
        }
        let legacy = std::mem::take(&mut self.totals);
        for (user, row) in legacy {
            for (tag, rep) in row {
                let bucket = match tag.as_str() {
                    t if t == EconomyScope::MetaOnly.tag() => &mut self.rep_meta,
                    t if t == EconomyScope::Required.tag() => &mut self.rep_required,
                    _ => continue,
                };
                *bucket.entry(user.clone()).or_insert(0.0) += rep;
            }
        }
    }

    fn bucket_mut(&mut self, scope: EconomyScope) -> &mut HashMap<String, f64> {
        match scope {
            EconomyScope::MetaOnly => &mut self.rep_meta,
            EconomyScope::Required => &mut self.rep_required,
        }
    }

    fn bucket(&self, scope: EconomyScope) -> &HashMap<String, f64> {
        match scope {
            EconomyScope::MetaOnly => &self.rep_meta,
            EconomyScope::Required => &self.rep_required,
        }
    }
}

/// Thread-safe scope-partitioned consumption-rep ledger.
#[derive(Debug, Default)]
pub struct ConsumptionRepLedger {
    inner: RwLock<LedgerState>,
}

impl ConsumptionRepLedger {
    pub fn new() -> Self {
        Self::default()
    }

    /// Record a consumption event. Returns the rep delta credited.
    ///
    /// The surprise weight is based on the number of *distinct prior consumers*
    /// of this feature. Repeat consumption by the same user does not re-credit.
    pub fn record_consumption(
        &self,
        user_id: &str,
        feature_id: &str,
        scope: EconomyScope,
    ) -> Result<f64, ConsumptionRepError> {
        if user_id.is_empty() {
            return Err(ConsumptionRepError::EmptyUser);
        }
        if feature_id.is_empty() {
            return Err(ConsumptionRepError::EmptyFeature);
        }

        let mut state = self.inner.write();
        let entry = state.consumers.entry(feature_id.to_owned()).or_default();
        if !entry.insert(user_id.to_owned()) {
            // Already consumed by this user — no re-credit.
            return Ok(0.0);
        }
        let consumers_before = (entry.len() as u64).saturating_sub(1);
        let delta = CONSUMPTION_REP_BASE / (1.0 + consumers_before as f64);

        let bucket = state.bucket_mut(scope);
        *bucket.entry(user_id.to_owned()).or_insert(0.0) += delta;
        Ok(delta)
    }

    /// Total consumption rep for `(user, scope)`. Returns 0.0 for unknown keys.
    pub fn rep_for(&self, user_id: &str, scope: EconomyScope) -> f64 {
        self.inner
            .read()
            .bucket(scope)
            .get(user_id)
            .copied()
            .unwrap_or(0.0)
    }

    /// Typed accessor — rep earned on the MetaOnly (free) rail only.
    /// F2 non-transferability: this view never reflects `rep_required`.
    pub fn rep_meta(&self, user_id: &str) -> f64 {
        self.rep_for(user_id, EconomyScope::MetaOnly)
    }

    /// Typed accessor — rep earned on the Required (paid) rail only.
    pub fn rep_required(&self, user_id: &str) -> f64 {
        self.rep_for(user_id, EconomyScope::Required)
    }

    /// Serializable snapshot of the full ledger state.
    pub fn snapshot(&self) -> impl Serialize {
        self.inner.read().clone()
    }

    /// Restore a ledger from a previously snapshotted state. Legacy nested
    /// `totals` are folded into the typed maps on load.
    pub fn restore(state_json: &str) -> Result<Self, serde_json::Error> {
        let mut state: LedgerState = serde_json::from_str(state_json)?;
        state.migrate_legacy();
        Ok(Self {
            inner: RwLock::new(state),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a5_first_consumer_earns_base() {
        let l = ConsumptionRepLedger::new();
        let d = l
            .record_consumption("alice", "feat-1", EconomyScope::Required)
            .unwrap();
        assert!((d - CONSUMPTION_REP_BASE).abs() < 1e-9);
        assert!((l.rep_for("alice", EconomyScope::Required) - CONSUMPTION_REP_BASE).abs() < 1e-9);
    }

    #[test]
    fn a5_later_consumers_earn_diminishing_rep() {
        let l = ConsumptionRepLedger::new();
        let d1 = l
            .record_consumption("alice", "f", EconomyScope::MetaOnly)
            .unwrap();
        let d2 = l
            .record_consumption("bob", "f", EconomyScope::MetaOnly)
            .unwrap();
        let d3 = l
            .record_consumption("carol", "f", EconomyScope::MetaOnly)
            .unwrap();
        assert!((d1 - 1.0).abs() < 1e-9);
        assert!((d2 - 0.5).abs() < 1e-9);
        assert!((d3 - (1.0 / 3.0)).abs() < 1e-9);
    }

    #[test]
    fn a5_repeat_consumption_no_recredit() {
        let l = ConsumptionRepLedger::new();
        let d1 = l
            .record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        let d2 = l
            .record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        assert!((d1 - 1.0).abs() < 1e-9);
        assert_eq!(d2, 0.0);
        assert!((l.rep_for("alice", EconomyScope::Required) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a5_scope_partitioned_totals() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f-r", EconomyScope::Required)
            .unwrap();
        l.record_consumption("alice", "f-m", EconomyScope::MetaOnly)
            .unwrap();
        assert!((l.rep_for("alice", EconomyScope::Required) - 1.0).abs() < 1e-9);
        assert!((l.rep_for("alice", EconomyScope::MetaOnly) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a5_empty_inputs_rejected() {
        let l = ConsumptionRepLedger::new();
        assert!(matches!(
            l.record_consumption("", "f", EconomyScope::Required),
            Err(ConsumptionRepError::EmptyUser)
        ));
        assert!(matches!(
            l.record_consumption("u", "", EconomyScope::Required),
            Err(ConsumptionRepError::EmptyFeature)
        ));
    }

    #[test]
    fn f1_typed_accessors_match_scoped_reads() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f-r", EconomyScope::Required)
            .unwrap();
        l.record_consumption("alice", "f-m", EconomyScope::MetaOnly)
            .unwrap();
        assert!((l.rep_required("alice") - 1.0).abs() < 1e-9);
        assert!((l.rep_meta("alice") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn f1_structural_isolation_meta_does_not_leak_into_required() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f", EconomyScope::MetaOnly)
            .unwrap();
        assert_eq!(l.rep_required("alice"), 0.0);
    }

    #[test]
    fn f1_structural_isolation_required_does_not_leak_into_meta() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        assert_eq!(l.rep_meta("alice"), 0.0);
    }

    #[test]
    fn f1_legacy_snapshot_migrates_into_typed_maps() {
        // Hand-craft a legacy nested snapshot (pre-F1 shape) and ensure
        // `restore` folds it into rep_meta / rep_required.
        let legacy = r#"{
            "rep_meta": {},
            "rep_required": {},
            "consumers": {},
            "totals": {
                "alice": {"meta_only": 0.5, "required": 0.25},
                "bob": {"required": 1.0}
            }
        }"#;
        let l = ConsumptionRepLedger::restore(legacy).unwrap();
        assert!((l.rep_meta("alice") - 0.5).abs() < 1e-9);
        assert!((l.rep_required("alice") - 0.25).abs() < 1e-9);
        assert!((l.rep_required("bob") - 1.0).abs() < 1e-9);
    }

    #[test]
    fn a5_snapshot_restore_roundtrip() {
        let l = ConsumptionRepLedger::new();
        l.record_consumption("alice", "f", EconomyScope::Required)
            .unwrap();
        l.record_consumption("bob", "f", EconomyScope::Required)
            .unwrap();
        let s = serde_json::to_string(&l.snapshot()).unwrap();
        let restored = ConsumptionRepLedger::restore(&s).unwrap();
        assert!((restored.rep_for("alice", EconomyScope::Required) - 1.0).abs() < 1e-9);
        assert!((restored.rep_for("bob", EconomyScope::Required) - 0.5).abs() < 1e-9);
    }
}
