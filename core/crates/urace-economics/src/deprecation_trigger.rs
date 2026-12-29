//! Bridges score decay floor events to forced deprecation and equity release.
//!
//! `DeprecationTrigger` implements `DecayWatcher` and is registered on a
//! `ScoreTracker`. When a feature reaches the floor it force-deprecates the
//! incumbent in the `ReplacementRegistry` and releases its equity to challengers
//! via `FeatureEquityLedger`.

use std::sync::{Arc, RwLock};

use crate::replacement::ReplacementRegistry;
use crate::score_decay::{DecayWatcher, ScoreTracker};

// ---------------------------------------------------------------------------
// DeprecationTrigger
// ---------------------------------------------------------------------------

/// Registered on a `ScoreTracker`; wired to a `ReplacementRegistry` and
/// (optionally) an external equity ledger handle.
///
/// The equity ledger is typed as `Arc<dyn EquityReleaser>` to avoid a direct
/// crate dependency on `urace-exchange` from within `urace-economics`.
pub struct DeprecationTrigger {
    pub replacement_registry: Arc<RwLock<ReplacementRegistry>>,
    /// Abstract equity release interface. Concrete impl lives in urace-exchange.
    pub equity_releaser: Option<Arc<dyn EquityReleaser>>,
}

/// Thin interface so urace-exchange can inject an equity ledger without
/// creating a circular crate dependency.
pub trait EquityReleaser: Send + Sync {
    /// Release all equity for `atom_id` and distribute to `challenger_ids`.
    fn release_all_to_challengers(&self, atom_id: &str, challenger_ids: &[String]);

    /// Return the current list of active challengers for `incumbent_id`.
    fn challengers_for(&self, incumbent_id: &str) -> Vec<String>;
}

impl DecayWatcher for DeprecationTrigger {
    fn on_decay_to_floor(&self, feature_id: &str, epoch: u64) {
        // 1. Force-deprecate in replacement registry.
        if let Ok(mut reg) = self.replacement_registry.write() {
            match reg.force_deprecate_incumbent(feature_id) {
                Ok(()) => {
                    tracing::info!(
                        feature_id,
                        epoch,
                        "decay floor reached: incumbent force-deprecated"
                    );
                }
                Err(e) => {
                    // Feature may not have a challenge record yet — not a hard error.
                    tracing::debug!(
                        feature_id,
                        epoch,
                        err = %e,
                        "decay floor: no replacement record for feature (continuing)"
                    );
                }
            }
        }

        // 2. Release equity to challengers.
        if let Some(ref releaser) = self.equity_releaser {
            let challengers = releaser.challengers_for(feature_id);
            if challengers.is_empty() {
                tracing::info!(
                    feature_id,
                    epoch,
                    "decay floor: no challengers registered — equity will remain unclaimed"
                );
            } else {
                releaser.release_all_to_challengers(feature_id, &challengers);
                tracing::info!(
                    feature_id,
                    epoch,
                    challenger_count = challengers.len(),
                    "decay floor: equity released to challengers"
                );
            }
        }
    }
}

// ---------------------------------------------------------------------------
// check_and_enforce_floor
// ---------------------------------------------------------------------------

/// Convenience function: evaluate `features` at `current_epoch` on `tracker`
/// and collect the IDs of any features that hit the floor this call.
///
/// Callers that want explicit feedback without installing a watcher can use
/// this instead of polling `effective_score` individually.
pub fn check_and_enforce_floor(
    tracker: &mut ScoreTracker,
    features: &[&str],
    current_epoch: u64,
) -> Vec<String> {
    features
        .iter()
        .filter_map(|&fid| {
            let score = tracker.effective_score(fid, current_epoch);
            if score <= 0.0 {
                Some(fid.to_owned())
            } else {
                None
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::replacement::ReplacementRegistry;
    use crate::score_decay::{ScoreDecayConfig, ScoreTracker};

    #[test]
    fn trigger_fires_on_floor_and_marks_registry() {
        let reg = Arc::new(RwLock::new(ReplacementRegistry::new(1)));

        // Seed a record so force_deprecate_incumbent finds something.
        {
            let mut r = reg.write().unwrap();
            r.record_epoch("challenger-x", "incumbent-x", 0.9, 0.5, 1);
        }

        let trigger = Arc::new(DeprecationTrigger {
            replacement_registry: Arc::clone(&reg),
            equity_releaser: None,
        });

        let config = ScoreDecayConfig {
            floor: 0.0,
            ..ScoreDecayConfig::default()
        };
        let mut tracker = ScoreTracker::new(config);
        tracker.register_decay_watcher(trigger);

        // No adoption → hits floor immediately.
        tracker.effective_score("incumbent-x", 5);

        let r = reg.read().unwrap();
        let record = r
            .records()
            .iter()
            .find(|rec| rec.incumbent_id == "incumbent-x")
            .unwrap();
        assert!(
            record.force_deprecated,
            "incumbent must be force-deprecated after floor hit"
        );
    }

    #[test]
    fn check_and_enforce_floor_returns_floor_features() {
        let config = ScoreDecayConfig {
            floor: 0.0,
            ..ScoreDecayConfig::default()
        };
        let mut tracker = ScoreTracker::new(config);
        // feat-a: no adoption → score 0.0 (floor); feat-b: adoption → score > 0
        tracker.record_adoption("feat-b", 0);

        let floor_ids = check_and_enforce_floor(&mut tracker, &["feat-a", "feat-b"], 10);
        assert!(
            floor_ids.contains(&"feat-a".to_owned()),
            "feat-a must be in floor list"
        );
        assert!(
            !floor_ids.contains(&"feat-b".to_owned()),
            "feat-b must not be in floor list"
        );
    }
}
