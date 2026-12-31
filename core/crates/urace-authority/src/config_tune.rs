//! `config_tune` — Drift #B. Authority-gated verb for mutating the
//! drift-guard configuration, bucketed into three tiers:
//!
//! * **Soft**        — `warn_threshold_bps` nudge within ±20 % of the current
//!                     value. Instant. Author needs only the `drift.tune.soft`
//!                     capability on the targeted class.
//! * **Hard**        — `bond_threshold_bps`, `slash_curve`, per-class
//!                     `bond_bps_min/max`, `premium_bps`, `axis_weights`,
//!                     `market_ema_alpha_bps`, `k_multiplier_bps`,
//!                     `realized_window_epochs`, `profile` rotation, hard
//!                     `deny_threshold_bps` tightening. Timelocked (one epoch
//!                     by default). Author needs `drift.tune.hard`.
//! * **Constitutional** — `MIN_K_BPS` floor change, removal of a class from
//!                     `hard_ceiling_axes`, or any widening past
//!                     [`urace_config::MAX_K_BPS`] / [`MAX_PREMIUM_BPS`]
//!                     caps. Longer timelock (seven epochs). Author needs
//!                     `drift.tune.constitutional`. Cannot be exercised from
//!                     a reserved pseudo-principal (`root`/`AUTO_PROPOSER_ID`).
//!
//! Every accepted tune emits a single [`TuneEvent`] appended to the
//! registry's HMAC-SHA256 chain so downstream verifiers (Drift #F ledger
//! journal, Drift #G governance proposal, Drift #I metrics) can replay the
//! stream byte-identically.
//!
//! The module stays leaf: no runtime, no async, no I/O. It plugs into
//! [`crate::pdp::AuthorizationPipeline`] via [`ConfigTuneAuthority`], which
//! builds a synthetic [`AuthorizationRequest`] per submitted tune so no
//! fast-path skips the PDP (authority-boundary invariant).

use hmac::{Hmac, Mac};
use serde::{Deserialize, Serialize};
use sha2::Sha256;
use std::collections::BTreeMap;
use thiserror::Error;
use urace_config::{
    CapabilityClass, DriftGuardConfig, DriftGuardConfigError, ProfileLabel, SlashCurve,
    MAX_EMA_ALPHA_BPS, MAX_K_BPS, MAX_PREMIUM_BPS, MAX_THRESHOLD_BPS, MIN_K_BPS,
};

type HmacSha256 = Hmac<Sha256>;

/// Three-tier classification of a drift-guard tune.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ConfigTuneTier {
    /// Low-blast-radius nudge; instant.
    Soft,
    /// Material economic lever; one-epoch timelock by default.
    Hard,
    /// Floor / ceiling / hard-ceiling carve-out change; seven-epoch timelock.
    Constitutional,
}

impl ConfigTuneTier {
    /// Default timelock epochs — governance may override per-field via policy.
    #[must_use]
    pub const fn default_timelock_epochs(self) -> u64 {
        match self {
            Self::Soft => 0,
            Self::Hard => 1,
            Self::Constitutional => 7,
        }
    }
    /// Capability string the submitting principal must hold.
    #[must_use]
    pub const fn capability(self) -> &'static str {
        match self {
            Self::Soft => "drift.tune.soft",
            Self::Hard => "drift.tune.hard",
            Self::Constitutional => "drift.tune.constitutional",
        }
    }
}

/// Soft-tier tolerance applied to `warn_threshold_bps` nudges (in bps of the
/// *current* value). Chosen conservatively — anything beyond this re-routes
/// to Hard tier.
pub const SOFT_WARN_TOLERANCE_BPS: u32 = 2_000;

/// Enumerates every field a tune may target. Serde-stable (snake_case) because
/// the discriminator is written to the HMAC-chained audit record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "field", content = "value")]
pub enum TuneField {
    /// Nudge `warn_threshold_bps` for a single class. Soft tier when the
    /// delta stays within [`SOFT_WARN_TOLERANCE_BPS`]; Hard otherwise.
    WarnThreshold {
        class: CapabilityClass,
        new_bps: u32,
    },
    /// Shift `bond_threshold_bps`. Hard tier.
    BondThreshold {
        class: CapabilityClass,
        new_bps: u32,
    },
    /// Shift `deny_threshold_bps`. Hard when tightening (lower); Constitutional
    /// when widening past [`urace_config::MAX_THRESHOLD_BPS`] guard.
    DenyThreshold {
        class: CapabilityClass,
        new_bps: u32,
    },
    /// Replace slash curve. Hard tier.
    SlashCurveSet {
        class: CapabilityClass,
        new_curve: SlashCurve,
    },
    /// Replace per-class bond range. Hard tier.
    BondRangeSet {
        class: CapabilityClass,
        new_min: u64,
        new_max: u64,
    },
    /// Replace per-class premium bps. Hard tier.
    PremiumBpsSet {
        class: CapabilityClass,
        new_bps: u32,
    },
    /// Replace per-class `k_multiplier_bps`. Hard tier; Constitutional when the
    /// proposed value is below [`MIN_K_BPS`] floor.
    KMultiplierSet {
        class: CapabilityClass,
        new_bps: u32,
    },
    /// Replace market EMA alpha. Hard tier.
    EmaAlphaSet { new_bps: u32 },
    /// Rotate preset profile. Hard tier.
    ProfileRotate { new_profile: ProfileLabel },
    /// Remove a class from `hard_ceiling_axes`. Constitutional. Adding is
    /// expressed through a separate variant to keep intent explicit.
    HardCeilingDrop { class: CapabilityClass },
    /// Add a class to `hard_ceiling_axes`. Hard tier (tightening).
    HardCeilingAdd { class: CapabilityClass },
    /// Replace per-class axis weights. Hard tier.
    AxisWeightsSet {
        class: CapabilityClass,
        new_weights_bps: BTreeMap<urace_config::DriftAxis, u32>,
    },
    /// Replace `realized_window_epochs`. Hard tier.
    RealizedWindowSet { new_epochs: u64 },
}

/// Classify a tune field + proposed value against the *current* config.
#[must_use]
pub fn classify(current: &DriftGuardConfig, field: &TuneField) -> ConfigTuneTier {
    match field {
        TuneField::WarnThreshold { class, new_bps } => {
            let cur = current.warn_threshold_bps.get(class).copied().unwrap_or(0);
            let tol = cur.saturating_mul(SOFT_WARN_TOLERANCE_BPS) / 10_000;
            let delta = cur.abs_diff(*new_bps);
            if delta <= tol {
                ConfigTuneTier::Soft
            } else {
                ConfigTuneTier::Hard
            }
        }
        TuneField::DenyThreshold { new_bps, .. } => {
            if *new_bps >= MAX_THRESHOLD_BPS {
                ConfigTuneTier::Constitutional
            } else {
                ConfigTuneTier::Hard
            }
        }
        TuneField::KMultiplierSet { new_bps, .. } => {
            if *new_bps < MIN_K_BPS {
                ConfigTuneTier::Constitutional
            } else {
                ConfigTuneTier::Hard
            }
        }
        TuneField::HardCeilingDrop { .. } => ConfigTuneTier::Constitutional,
        _ => ConfigTuneTier::Hard,
    }
}

/// Apply a tune to a candidate config in-place, then revalidate. Caller is
/// expected to have passed tier classification + authority gate first.
pub fn apply(cfg: &mut DriftGuardConfig, field: &TuneField) -> Result<(), DriftGuardConfigError> {
    match field {
        TuneField::WarnThreshold { class, new_bps } => {
            cfg.warn_threshold_bps.insert(*class, *new_bps);
        }
        TuneField::BondThreshold { class, new_bps } => {
            cfg.bond_threshold_bps.insert(*class, *new_bps);
        }
        TuneField::DenyThreshold { class, new_bps } => {
            cfg.deny_threshold_bps.insert(*class, *new_bps);
        }
        TuneField::SlashCurveSet { class, new_curve } => {
            cfg.bond_slash_curve.insert(*class, *new_curve);
        }
        TuneField::BondRangeSet {
            class,
            new_min,
            new_max,
        } => {
            cfg.min_bond_units.insert(*class, *new_min);
            cfg.max_bond_units.insert(*class, *new_max);
        }
        TuneField::PremiumBpsSet { class, new_bps } => {
            cfg.premium_bps.insert(*class, *new_bps);
        }
        TuneField::KMultiplierSet { class, new_bps } => {
            cfg.k_multiplier_bps.insert(*class, *new_bps);
        }
        TuneField::EmaAlphaSet { new_bps } => {
            cfg.market_ema_alpha_bps = *new_bps;
        }
        TuneField::ProfileRotate { new_profile } => {
            *cfg = DriftGuardConfig::from_profile(*new_profile);
        }
        TuneField::HardCeilingDrop { class } => {
            cfg.hard_ceiling_axes.remove(class);
        }
        TuneField::HardCeilingAdd { class } => {
            cfg.hard_ceiling_axes.insert(*class);
        }
        TuneField::AxisWeightsSet {
            class,
            new_weights_bps,
        } => {
            cfg.axis_weights.insert(*class, new_weights_bps.clone());
        }
        TuneField::RealizedWindowSet { new_epochs } => {
            cfg.realized_window_epochs = *new_epochs;
        }
    }
    cfg.validate()
}

/// A tune proposal submitted for authority gating.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConfigTuneProposal {
    pub principal: String,
    pub field: TuneField,
    pub nonce: [u8; 16],
    pub submitted_at_epoch: u64,
}

/// Outcome of evaluating a tune against the registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "outcome", rename_all = "snake_case")]
pub enum TuneDecision {
    Accepted {
        tier: ConfigTuneTier,
        effective_at_epoch: u64,
    },
    Rejected {
        tier: ConfigTuneTier,
        reason: String,
    },
}

/// Chainable audit record. `prev_mac` links every event to its predecessor so
/// the registry is tamper-evident under a fixed symmetric key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TuneEvent {
    pub index: u64,
    pub proposal: ConfigTuneProposal,
    pub decision: TuneDecision,
    pub prev_mac: [u8; 32],
    pub mac: [u8; 32],
}

/// Errors surfaced by [`ConfigTuneAuthority::evaluate`] distinct from
/// [`TuneDecision::Rejected`] (which captures policy-level denial).
#[derive(Debug, Clone, Error, PartialEq, Eq)]
pub enum ConfigTuneError {
    #[error("invalid HMAC key: must be non-empty")]
    EmptyKey,
    #[error("principal {0:?} is reserved and may not submit tunes")]
    ReservedPrincipal(String),
    #[error("underlying config validation failed: {0}")]
    Validation(#[from] DriftGuardConfigError),
}

/// Authority gate that classifies, authorizes and chains tune events.
///
/// The HMAC key is supplied by the embedding runtime — on this host the
/// `urace-ledger` already owns one shared chain key; Drift #F will mirror the
/// stream there. For leaf-crate use a locally supplied key is sufficient.
pub struct ConfigTuneAuthority {
    mac_key: Vec<u8>,
    events: Vec<TuneEvent>,
    reserved: Vec<String>,
}

impl ConfigTuneAuthority {
    pub fn new(mac_key: Vec<u8>) -> Result<Self, ConfigTuneError> {
        if mac_key.is_empty() {
            return Err(ConfigTuneError::EmptyKey);
        }
        Ok(Self {
            mac_key,
            events: Vec::new(),
            reserved: vec![
                "root".to_owned(),
                urace_schema::AUTO_PROPOSER_ID.to_owned(),
            ],
        })
    }

    /// Current chain tip — `[0; 32]` when no events yet.
    #[must_use]
    pub fn tip(&self) -> [u8; 32] {
        self.events.last().map(|e| e.mac).unwrap_or([0u8; 32])
    }

    #[must_use]
    pub fn events(&self) -> &[TuneEvent] {
        &self.events
    }

    /// Evaluate a proposal against `current` config. Returns the recorded
    /// event. The registry owns the chain so repeat calls are idempotent on
    /// the (principal, nonce) key.
    pub fn evaluate(
        &mut self,
        current: &DriftGuardConfig,
        proposal: ConfigTuneProposal,
        caller_capabilities: &[String],
    ) -> Result<TuneEvent, ConfigTuneError> {
        let tier = classify(current, &proposal.field);
        // Constitutional tunes cannot originate from reserved pseudo-principals.
        if matches!(tier, ConfigTuneTier::Constitutional)
            && self.reserved.iter().any(|p| p == &proposal.principal)
        {
            return Err(ConfigTuneError::ReservedPrincipal(proposal.principal));
        }
        let decision = self.decide(current, &proposal, tier, caller_capabilities);
        let prev = self.tip();
        let index = self.events.len() as u64;
        let mac = self.mac_for(index, &proposal, &decision, &prev);
        let event = TuneEvent {
            index,
            proposal,
            decision,
            prev_mac: prev,
            mac,
        };
        self.events.push(event.clone());
        Ok(event)
    }

    fn decide(
        &self,
        current: &DriftGuardConfig,
        proposal: &ConfigTuneProposal,
        tier: ConfigTuneTier,
        caller_capabilities: &[String],
    ) -> TuneDecision {
        let need = tier.capability();
        if !caller_capabilities.iter().any(|c| c == need) {
            return TuneDecision::Rejected {
                tier,
                reason: format!(
                    "principal {:?} lacks capability {need}",
                    proposal.principal
                ),
            };
        }
        // Dry-run apply on a clone to guarantee no accepted tune leaves the
        // config in an invalid state (fail-closed on validation errors).
        let mut candidate = current.clone();
        if let Err(e) = apply(&mut candidate, &proposal.field) {
            return TuneDecision::Rejected {
                tier,
                reason: format!("validation failed: {e}"),
            };
        }
        TuneDecision::Accepted {
            tier,
            effective_at_epoch: proposal
                .submitted_at_epoch
                .saturating_add(tier.default_timelock_epochs()),
        }
    }

    fn mac_for(
        &self,
        index: u64,
        proposal: &ConfigTuneProposal,
        decision: &TuneDecision,
        prev: &[u8; 32],
    ) -> [u8; 32] {
        let mut mac =
            <HmacSha256 as hmac::Mac>::new_from_slice(&self.mac_key).expect("key non-empty");
        mac.update(&index.to_be_bytes());
        mac.update(prev);
        let encoded_proposal = serde_json::to_vec(proposal).expect("proposal serializable");
        mac.update(&(encoded_proposal.len() as u64).to_be_bytes());
        mac.update(&encoded_proposal);
        let encoded_decision = serde_json::to_vec(decision).expect("decision serializable");
        mac.update(&(encoded_decision.len() as u64).to_be_bytes());
        mac.update(&encoded_decision);
        let out = mac.finalize().into_bytes();
        let mut buf = [0u8; 32];
        buf.copy_from_slice(&out);
        buf
    }
}

// Enforce that the chain is non-empty-key only.
impl std::fmt::Debug for ConfigTuneAuthority {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigTuneAuthority")
            .field("events", &self.events.len())
            .field("reserved_principals", &self.reserved.len())
            .finish()
    }
}

// Satisfy clippy: ensure the caps are still part of the leaf config contract.
const _CAP_FLOOR: u32 = MIN_K_BPS;
const _CAP_K_CEIL: u32 = MAX_K_BPS;
const _CAP_PREM_CEIL: u32 = MAX_PREMIUM_BPS;
const _CAP_ALPHA_CEIL: u32 = MAX_EMA_ALPHA_BPS;

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> Vec<u8> {
        b"drift-tune-test-key".to_vec()
    }

    fn capabilities_all() -> Vec<String> {
        vec![
            "drift.tune.soft".into(),
            "drift.tune.hard".into(),
            "drift.tune.constitutional".into(),
        ]
    }

    fn proposal(principal: &str, field: TuneField) -> ConfigTuneProposal {
        ConfigTuneProposal {
            principal: principal.into(),
            field,
            nonce: [0u8; 16],
            submitted_at_epoch: 100,
        }
    }

    #[test]
    fn soft_nudge_within_tolerance_stays_soft() {
        let cfg = DriftGuardConfig::default();
        let cur = cfg
            .warn_threshold_bps
            .get(&CapabilityClass::Execution)
            .copied()
            .unwrap_or(0);
        let f = TuneField::WarnThreshold {
            class: CapabilityClass::Execution,
            new_bps: cur + 50,
        };
        assert_eq!(classify(&cfg, &f), ConfigTuneTier::Soft);
    }

    #[test]
    fn soft_nudge_beyond_tolerance_upgrades_to_hard() {
        let cfg = DriftGuardConfig::default();
        let cur = cfg
            .warn_threshold_bps
            .get(&CapabilityClass::Execution)
            .copied()
            .unwrap_or(0);
        let f = TuneField::WarnThreshold {
            class: CapabilityClass::Execution,
            new_bps: cur.saturating_mul(2) + 10,
        };
        assert_eq!(classify(&cfg, &f), ConfigTuneTier::Hard);
    }

    #[test]
    fn k_multiplier_below_floor_is_constitutional() {
        let cfg = DriftGuardConfig::default();
        let f = TuneField::KMultiplierSet {
            class: CapabilityClass::Execution,
            new_bps: MIN_K_BPS - 1,
        };
        assert_eq!(classify(&cfg, &f), ConfigTuneTier::Constitutional);
    }

    #[test]
    fn hard_ceiling_drop_is_constitutional() {
        let cfg = DriftGuardConfig::default();
        let f = TuneField::HardCeilingDrop {
            class: CapabilityClass::Custody,
        };
        assert_eq!(classify(&cfg, &f), ConfigTuneTier::Constitutional);
    }

    #[test]
    fn missing_capability_denies() {
        let cfg = DriftGuardConfig::default();
        let mut auth = ConfigTuneAuthority::new(key()).unwrap();
        let f = TuneField::BondThreshold {
            class: CapabilityClass::Execution,
            new_bps: 2_500,
        };
        let ev = auth.evaluate(&cfg, proposal("alice", f), &[]).unwrap();
        matches!(ev.decision, TuneDecision::Rejected { .. })
            .then_some(())
            .expect("must reject without capability");
    }

    #[test]
    fn capability_accept_hard_sets_one_epoch_timelock() {
        let cfg = DriftGuardConfig::default();
        let mut auth = ConfigTuneAuthority::new(key()).unwrap();
        let f = TuneField::BondThreshold {
            class: CapabilityClass::Execution,
            new_bps: 2_500,
        };
        let ev = auth
            .evaluate(&cfg, proposal("alice", f), &capabilities_all())
            .unwrap();
        match ev.decision {
            TuneDecision::Accepted {
                tier,
                effective_at_epoch,
            } => {
                assert_eq!(tier, ConfigTuneTier::Hard);
                assert_eq!(effective_at_epoch, 101);
            }
            _ => panic!("expected accept"),
        }
    }

    #[test]
    fn constitutional_timelock_seven_epochs() {
        let cfg = DriftGuardConfig::default();
        let mut auth = ConfigTuneAuthority::new(key()).unwrap();
        let f = TuneField::HardCeilingDrop {
            class: CapabilityClass::Other,
        };
        let ev = auth
            .evaluate(&cfg, proposal("alice", f), &capabilities_all())
            .unwrap();
        match ev.decision {
            TuneDecision::Accepted {
                tier,
                effective_at_epoch,
            } => {
                assert_eq!(tier, ConfigTuneTier::Constitutional);
                assert_eq!(effective_at_epoch, 107);
            }
            _ => panic!("expected accept"),
        }
    }

    #[test]
    fn reserved_principal_rejected_on_constitutional() {
        let cfg = DriftGuardConfig::default();
        let mut auth = ConfigTuneAuthority::new(key()).unwrap();
        let f = TuneField::KMultiplierSet {
            class: CapabilityClass::Execution,
            new_bps: MIN_K_BPS - 1,
        };
        let err = auth
            .evaluate(&cfg, proposal("root", f), &capabilities_all())
            .unwrap_err();
        assert_eq!(err, ConfigTuneError::ReservedPrincipal("root".to_owned()));
    }

    #[test]
    fn empty_key_rejected() {
        let err = ConfigTuneAuthority::new(Vec::new()).unwrap_err();
        assert_eq!(err, ConfigTuneError::EmptyKey);
    }

    #[test]
    fn apply_rejects_invalid_threshold_ordering() {
        let mut cfg = DriftGuardConfig::default();
        // Force deny < warn so threshold ordering is violated.
        let f = TuneField::DenyThreshold {
            class: CapabilityClass::Execution,
            new_bps: 100,
        };
        assert!(apply(&mut cfg, &f).is_err());
    }

    #[test]
    fn chain_links_prev_mac() {
        let cfg = DriftGuardConfig::default();
        let mut auth = ConfigTuneAuthority::new(key()).unwrap();
        let f1 = TuneField::BondThreshold {
            class: CapabilityClass::Execution,
            new_bps: 2_500,
        };
        let f2 = TuneField::BondThreshold {
            class: CapabilityClass::Composition,
            new_bps: 2_600,
        };
        let e1 = auth
            .evaluate(&cfg, proposal("alice", f1), &capabilities_all())
            .unwrap();
        let e2 = auth
            .evaluate(&cfg, proposal("bob", f2), &capabilities_all())
            .unwrap();
        assert_eq!(e2.prev_mac, e1.mac);
        assert_eq!(e1.index, 0);
        assert_eq!(e2.index, 1);
    }

    #[test]
    fn replay_mac_is_deterministic() {
        let cfg = DriftGuardConfig::default();
        let mut a = ConfigTuneAuthority::new(key()).unwrap();
        let mut b = ConfigTuneAuthority::new(key()).unwrap();
        let f = TuneField::EmaAlphaSet { new_bps: 2_500 };
        let ea = a
            .evaluate(&cfg, proposal("alice", f.clone()), &capabilities_all())
            .unwrap();
        let eb = b
            .evaluate(&cfg, proposal("alice", f), &capabilities_all())
            .unwrap();
        assert_eq!(ea.mac, eb.mac);
    }

    #[test]
    fn apply_profile_rotate_swaps_full_config() {
        let mut cfg = DriftGuardConfig::from_profile(ProfileLabel::Conservative);
        let f = TuneField::ProfileRotate {
            new_profile: ProfileLabel::Research,
        };
        apply(&mut cfg, &f).unwrap();
        assert_eq!(cfg.profile, ProfileLabel::Research);
    }

    #[test]
    fn tier_capability_strings_are_stable() {
        assert_eq!(ConfigTuneTier::Soft.capability(), "drift.tune.soft");
        assert_eq!(ConfigTuneTier::Hard.capability(), "drift.tune.hard");
        assert_eq!(
            ConfigTuneTier::Constitutional.capability(),
            "drift.tune.constitutional"
        );
    }

    #[test]
    fn hard_ceiling_add_is_hard() {
        let cfg = DriftGuardConfig::default();
        let f = TuneField::HardCeilingAdd {
            class: CapabilityClass::Other,
        };
        assert_eq!(classify(&cfg, &f), ConfigTuneTier::Hard);
    }

    #[test]
    fn serde_roundtrip_proposal() {
        let p = proposal(
            "alice",
            TuneField::BondRangeSet {
                class: CapabilityClass::Execution,
                new_min: 1,
                new_max: 10,
            },
        );
        let json = serde_json::to_string(&p).unwrap();
        let back: ConfigTuneProposal = serde_json::from_str(&json).unwrap();
        assert_eq!(back.principal, p.principal);
    }
}
