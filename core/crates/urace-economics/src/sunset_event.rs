//! E10 — SunsetEvent: feature retirement via three paths.
//!
//! A feature retires when any of the following holds:
//!
//! 1. `NaturalDeath` — no borrows for `natural_death_idle_epochs`.
//! 2. `Superseded`   — a strictly-dominating replacement mint exists
//!                     (same intent hash, newer provenance, dominates
//!                     every quality dimension).
//! 3. `GovernanceVote` — explicit retirement proposal approved on-chain.
//!
//! Sunset is a pure-policy module: it classifies the trigger, builds the
//! `SunsetEvent`, and lets the caller apply the side effects:
//!   - `PaidBuyerRegistry::clear_feature(hash)`  (E7 ban lifted)
//!   - Composition registry: mark deprecated
//!   - Royalty distribution: stop
//!
//! The classifier is deterministic given its inputs; dispatchers chain in
//! order `GovernanceVote → Superseded → NaturalDeath` so an explicit
//! governance decision always wins against passive conditions.

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::paid_buyer_registry::{FeatureHash, PaidBuyerRegistry};

/// Retirement trigger.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SunsetReason {
    /// Feature idle for ≥ `natural_death_idle_epochs`.
    NaturalDeath { idle_epochs: u64 },
    /// A strictly-dominating replacement exists.
    Superseded { replacement_hash: FeatureHash },
    /// Governance proposal approved the retirement.
    GovernanceVote { proposal_id: String },
}

/// Emitted when a feature retires.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SunsetEvent {
    pub feature_hash: FeatureHash,
    pub reason: SunsetReason,
    pub epoch: u64,
}

/// Snapshot of a feature's state used by the classifier.
#[derive(Debug, Clone, Copy)]
pub struct FeatureSunsetInput<'a> {
    pub last_borrow_epoch: u64,
    pub current_epoch: u64,
    pub replacement_hash: Option<&'a str>,
    pub governance_proposal_id: Option<&'a str>,
}

/// Idle-epoch threshold for `NaturalDeath`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SunsetConfig {
    pub natural_death_idle_epochs: u64,
}

impl Default for SunsetConfig {
    fn default() -> Self {
        Self {
            natural_death_idle_epochs: 365,
        }
    }
}

#[derive(Debug, Error, PartialEq, Eq, Clone)]
pub enum SunsetError {
    #[error("current_epoch {current} precedes last_borrow_epoch {last}")]
    EpochRegression { current: u64, last: u64 },
}

/// Classify the retirement trigger for `feature_hash`.
///
/// Returns `Ok(None)` when the feature still lives. Governance beats
/// Superseded beats NaturalDeath.
pub fn classify_sunset(
    feature_hash: &str,
    input: &FeatureSunsetInput<'_>,
    cfg: &SunsetConfig,
) -> Result<Option<SunsetEvent>, SunsetError> {
    if input.current_epoch < input.last_borrow_epoch {
        return Err(SunsetError::EpochRegression {
            current: input.current_epoch,
            last: input.last_borrow_epoch,
        });
    }
    if let Some(prop) = input.governance_proposal_id {
        return Ok(Some(SunsetEvent {
            feature_hash: feature_hash.to_owned(),
            reason: SunsetReason::GovernanceVote {
                proposal_id: prop.to_owned(),
            },
            epoch: input.current_epoch,
        }));
    }
    if let Some(rep) = input.replacement_hash {
        return Ok(Some(SunsetEvent {
            feature_hash: feature_hash.to_owned(),
            reason: SunsetReason::Superseded {
                replacement_hash: rep.to_owned(),
            },
            epoch: input.current_epoch,
        }));
    }
    let idle = input.current_epoch - input.last_borrow_epoch;
    if idle >= cfg.natural_death_idle_epochs {
        return Ok(Some(SunsetEvent {
            feature_hash: feature_hash.to_owned(),
            reason: SunsetReason::NaturalDeath { idle_epochs: idle },
            epoch: input.current_epoch,
        }));
    }
    Ok(None)
}

/// Apply a SunsetEvent to the paid-buyer registry — the one side effect
/// this crate owns. Composition deprecation and royalty cutoff are
/// applied by their owning crates on the same event.
pub fn apply_sunset_to_paid_buyers(registry: &mut PaidBuyerRegistry, event: &SunsetEvent) {
    registry.clear_feature(&event.feature_hash);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn cfg() -> SunsetConfig {
        SunsetConfig::default()
    }

    fn input<'a>(
        last: u64,
        current: u64,
        rep: Option<&'a str>,
        prop: Option<&'a str>,
    ) -> FeatureSunsetInput<'a> {
        FeatureSunsetInput {
            last_borrow_epoch: last,
            current_epoch: current,
            replacement_hash: rep,
            governance_proposal_id: prop,
        }
    }

    #[test]
    fn e10_live_feature_returns_none() {
        let i = input(100, 200, None, None);
        assert!(classify_sunset("h1", &i, &cfg()).unwrap().is_none());
    }

    #[test]
    fn e10_natural_death_at_threshold() {
        let i = input(0, cfg().natural_death_idle_epochs, None, None);
        let got = classify_sunset("h1", &i, &cfg()).unwrap().unwrap();
        assert_eq!(got.feature_hash, "h1");
        assert!(matches!(got.reason, SunsetReason::NaturalDeath { .. }));
    }

    #[test]
    fn e10_natural_death_below_threshold_is_live() {
        let i = input(0, cfg().natural_death_idle_epochs - 1, None, None);
        assert!(classify_sunset("h1", &i, &cfg()).unwrap().is_none());
    }

    #[test]
    fn e10_superseded_fires_even_if_still_recent() {
        let i = input(100, 101, Some("h2"), None);
        let got = classify_sunset("h1", &i, &cfg()).unwrap().unwrap();
        assert!(matches!(
            got.reason,
            SunsetReason::Superseded { replacement_hash } if replacement_hash == "h2"
        ));
    }

    #[test]
    fn e10_governance_beats_superseded() {
        let i = input(100, 101, Some("h2"), Some("prop-42"));
        let got = classify_sunset("h1", &i, &cfg()).unwrap().unwrap();
        assert!(matches!(
            got.reason,
            SunsetReason::GovernanceVote { proposal_id } if proposal_id == "prop-42"
        ));
    }

    #[test]
    fn e10_governance_beats_natural_death() {
        let i = input(
            0,
            cfg().natural_death_idle_epochs + 10,
            None,
            Some("prop-7"),
        );
        let got = classify_sunset("h1", &i, &cfg()).unwrap().unwrap();
        assert!(matches!(got.reason, SunsetReason::GovernanceVote { .. }));
    }

    #[test]
    fn e10_epoch_regression_rejected() {
        let i = input(100, 50, None, None);
        assert!(matches!(
            classify_sunset("h1", &i, &cfg()),
            Err(SunsetError::EpochRegression { .. })
        ));
    }

    #[test]
    fn e10_apply_sunset_lifts_paid_buyer_ban() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-1", "alice");
        assert!(reg.is_banned("feat-1", "alice"));
        let event = SunsetEvent {
            feature_hash: "feat-1".to_owned(),
            reason: SunsetReason::NaturalDeath { idle_epochs: 400 },
            epoch: 1000,
        };
        apply_sunset_to_paid_buyers(&mut reg, &event);
        assert!(!reg.is_banned("feat-1", "alice"));
    }

    #[test]
    fn e10_apply_sunset_other_features_untouched() {
        let mut reg = PaidBuyerRegistry::new();
        reg.record_paid_buyer("feat-1", "alice");
        reg.record_paid_buyer("feat-2", "bob");
        let event = SunsetEvent {
            feature_hash: "feat-1".to_owned(),
            reason: SunsetReason::NaturalDeath { idle_epochs: 400 },
            epoch: 1,
        };
        apply_sunset_to_paid_buyers(&mut reg, &event);
        assert!(!reg.is_banned("feat-1", "alice"));
        assert!(reg.is_banned("feat-2", "bob"));
    }

    #[test]
    fn e10_serde_roundtrip() {
        let event = SunsetEvent {
            feature_hash: "h".to_owned(),
            reason: SunsetReason::Superseded {
                replacement_hash: "h2".to_owned(),
            },
            epoch: 42,
        };
        let json = serde_json::to_string(&event).unwrap();
        let back: SunsetEvent = serde_json::from_str(&json).unwrap();
        assert_eq!(back, event);
    }
}
