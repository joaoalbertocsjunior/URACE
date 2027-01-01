//! `SizeClassRegistry` — tracks per-class envelope occupancy and promotes the
//! active mint class when occupancy ≥ 0.75 of capacity.
//!
//! Rule E of the six-integration rules:
//! - Envelopes are minted into a single `SizeClass`; class is immutable per envelope.
//! - When the active class reaches `promotion_threshold × capacity` occupancy,
//!   the next active class advances to `SizeClass::next()` (if any).
//! - A governance ceiling can cap promotion at a specific class — promotion
//!   never crosses the ceiling, even if occupancy would otherwise force it.
//! - All promotion is irreversible for the duration a ceiling is in place.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::meta_logic_envelope::{EnvelopeId, MetaLogicEnvelope};
use urace_types::SizeClass;

/// Default occupancy threshold that triggers promotion: 0.75.
pub const DEFAULT_PROMOTION_THRESHOLD: f64 = 0.75;

/// Immutable ordered list used to iterate size classes bottom-to-top.
const CLASS_ORDER: [SizeClass; 5] = [
    SizeClass::Micro,
    SizeClass::Small,
    SizeClass::Medium,
    SizeClass::Large,
    SizeClass::XLarge,
];

/// Registry configuration. Capacities override `SizeClass::default_capacity`
/// on a per-class basis; omitted classes fall back to the default.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SizeClassRegistryConfig {
    /// Explicit capacity override per class.
    pub capacities: BTreeMap<SizeClass, u64>,
    /// Occupancy fraction that triggers promotion to the next class.
    /// Must be in `(0.0, 1.0]`.
    pub promotion_threshold: f64,
    /// Highest class promotion may reach. Governance may lower this at any
    /// time; once set, promotion never crosses the ceiling.
    pub ceiling: SizeClass,
    /// Starting active class (new mints go here until promotion).
    pub initial_active: SizeClass,
}

impl Default for SizeClassRegistryConfig {
    fn default() -> Self {
        Self {
            capacities: BTreeMap::new(),
            promotion_threshold: DEFAULT_PROMOTION_THRESHOLD,
            ceiling: SizeClass::XLarge,
            initial_active: SizeClass::Micro,
        }
    }
}

#[derive(Debug, Error, PartialEq)]
pub enum RegistryError {
    #[error("envelope id {0} already registered")]
    DuplicateEnvelope(EnvelopeId),
    #[error("envelope class {envelope:?} does not match active class {active:?}")]
    ClassMismatch {
        envelope: SizeClass,
        active: SizeClass,
    },
    #[error("promotion threshold {0} out of range (0.0, 1.0]")]
    InvalidThreshold(f64),
    #[error("initial active class {initial:?} is above ceiling {ceiling:?}")]
    InitialAboveCeiling {
        initial: SizeClass,
        ceiling: SizeClass,
    },
}

/// Promotion registry.
#[derive(Debug, Clone)]
pub struct SizeClassRegistry {
    config: SizeClassRegistryConfig,
    active: SizeClass,
    occupancy: BTreeMap<SizeClass, u64>,
    /// Record of (envelope_id, size_class) so class-at-registration is
    /// recoverable without re-reading the envelope.
    minted: BTreeMap<EnvelopeId, SizeClass>,
}

impl SizeClassRegistry {
    /// Build a registry; validates threshold and initial-vs-ceiling.
    pub fn new(config: SizeClassRegistryConfig) -> Result<Self, RegistryError> {
        if !(config.promotion_threshold > 0.0 && config.promotion_threshold <= 1.0) {
            return Err(RegistryError::InvalidThreshold(config.promotion_threshold));
        }
        if config.initial_active > config.ceiling {
            return Err(RegistryError::InitialAboveCeiling {
                initial: config.initial_active,
                ceiling: config.ceiling,
            });
        }
        let active = config.initial_active;
        Ok(Self {
            config,
            active,
            occupancy: BTreeMap::new(),
            minted: BTreeMap::new(),
        })
    }

    /// Current class into which new mints are placed.
    pub fn active_class(&self) -> SizeClass {
        self.active
    }

    /// Current governance ceiling.
    pub fn ceiling(&self) -> SizeClass {
        self.config.ceiling
    }

    /// Effective capacity of a class (override or default).
    pub fn capacity_of(&self, class: SizeClass) -> u64 {
        self.config
            .capacities
            .get(&class)
            .copied()
            .unwrap_or_else(|| class.default_capacity())
    }

    /// Current occupancy of a class.
    pub fn occupancy_of(&self, class: SizeClass) -> u64 {
        self.occupancy.get(&class).copied().unwrap_or(0)
    }

    /// Registered size class for an envelope, if minted here.
    pub fn minted_class(&self, id: &EnvelopeId) -> Option<SizeClass> {
        self.minted.get(id).copied()
    }

    /// Lower the ceiling. Raising is deliberately not supported here — a
    /// governance-approved raise rebuilds the registry.
    pub fn lower_ceiling(&mut self, new_ceiling: SizeClass) {
        if new_ceiling < self.config.ceiling {
            self.config.ceiling = new_ceiling;
            if self.active > new_ceiling {
                self.active = new_ceiling;
            }
        }
    }

    /// Register a freshly minted envelope. The envelope's `size_class` must
    /// equal the registry's current `active_class` — callers should read
    /// `active_class()` first, build the envelope at that class, then register.
    ///
    /// Post-condition: occupancy incremented; if the new occupancy crosses the
    /// promotion threshold, `active_class` advances (bounded by ceiling).
    pub fn register(&mut self, envelope: &MetaLogicEnvelope) -> Result<(), RegistryError> {
        if self.minted.contains_key(envelope.id()) {
            return Err(RegistryError::DuplicateEnvelope(envelope.id().clone()));
        }
        if envelope.size_class() != self.active {
            return Err(RegistryError::ClassMismatch {
                envelope: envelope.size_class(),
                active: self.active,
            });
        }
        let class = envelope.size_class();
        *self.occupancy.entry(class).or_insert(0) += 1;
        self.minted.insert(envelope.id().clone(), class);
        self.maybe_promote();
        Ok(())
    }

    /// Internal: if occupancy of the current `active` class has reached the
    /// promotion threshold, advance active to the next class — but never
    /// above the ceiling.
    fn maybe_promote(&mut self) {
        let current = self.active;
        let cap = self.capacity_of(current);
        if cap == 0 {
            return;
        }
        let threshold_units = ((cap as f64) * self.config.promotion_threshold).ceil() as u64;
        let occ = self.occupancy_of(current);
        if occ >= threshold_units {
            if let Some(next) = current.next() {
                if next <= self.config.ceiling {
                    self.active = next;
                }
            }
        }
    }

    /// Diagnostic: occupancy snapshot across all classes.
    pub fn snapshot(&self) -> BTreeMap<SizeClass, u64> {
        let mut out = BTreeMap::new();
        for c in CLASS_ORDER.iter() {
            out.insert(*c, self.occupancy_of(*c));
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::capability_model::CapabilityId;
    use std::collections::BTreeSet;

    fn scope() -> BTreeSet<String> {
        let mut s = BTreeSet::new();
        s.insert("t".to_string());
        s
    }

    fn envelope(id: &str, class: SizeClass) -> MetaLogicEnvelope {
        MetaLogicEnvelope::new(
            EnvelopeId::new(id),
            CapabilityId::new(format!("cap-{id}")),
            class,
            scope(),
            0,
        )
        .unwrap()
    }

    fn tiny_registry() -> SizeClassRegistry {
        let mut caps = BTreeMap::new();
        caps.insert(SizeClass::Micro, 4);
        caps.insert(SizeClass::Small, 4);
        caps.insert(SizeClass::Medium, 4);
        caps.insert(SizeClass::Large, 4);
        caps.insert(SizeClass::XLarge, 4);
        SizeClassRegistry::new(SizeClassRegistryConfig {
            capacities: caps,
            promotion_threshold: 0.75,
            ceiling: SizeClass::XLarge,
            initial_active: SizeClass::Micro,
        })
        .unwrap()
    }

    #[test]
    fn promotes_at_threshold() {
        let mut r = tiny_registry();
        assert_eq!(r.active_class(), SizeClass::Micro);
        // cap=4, threshold=0.75 → promote at occupancy >= 3
        r.register(&envelope("a", SizeClass::Micro)).unwrap();
        assert_eq!(r.active_class(), SizeClass::Micro);
        r.register(&envelope("b", SizeClass::Micro)).unwrap();
        assert_eq!(r.active_class(), SizeClass::Micro);
        r.register(&envelope("c", SizeClass::Micro)).unwrap();
        // occ=3, threshold_units=ceil(4*0.75)=3 → promote
        assert_eq!(r.active_class(), SizeClass::Small);
    }

    #[test]
    fn class_mismatch_rejected() {
        let mut r = tiny_registry();
        let err = r.register(&envelope("x", SizeClass::Small)).unwrap_err();
        assert_eq!(
            err,
            RegistryError::ClassMismatch {
                envelope: SizeClass::Small,
                active: SizeClass::Micro,
            }
        );
    }

    #[test]
    fn duplicate_envelope_rejected() {
        let mut r = tiny_registry();
        r.register(&envelope("a", SizeClass::Micro)).unwrap();
        let err = r.register(&envelope("a", SizeClass::Micro)).unwrap_err();
        assert_eq!(err, RegistryError::DuplicateEnvelope(EnvelopeId::new("a")));
    }

    #[test]
    fn ceiling_blocks_promotion() {
        let mut caps = BTreeMap::new();
        caps.insert(SizeClass::Micro, 4);
        let mut r = SizeClassRegistry::new(SizeClassRegistryConfig {
            capacities: caps,
            promotion_threshold: 0.75,
            ceiling: SizeClass::Micro, // ceiling pinned
            initial_active: SizeClass::Micro,
        })
        .unwrap();
        for id in ["a", "b", "c", "d"] {
            r.register(&envelope(id, SizeClass::Micro)).unwrap();
        }
        // Would otherwise promote, but ceiling caps it.
        assert_eq!(r.active_class(), SizeClass::Micro);
    }

    #[test]
    fn lower_ceiling_pulls_active_down() {
        let mut r = tiny_registry();
        for id in ["a", "b", "c"] {
            r.register(&envelope(id, SizeClass::Micro)).unwrap();
        }
        assert_eq!(r.active_class(), SizeClass::Small);
        r.lower_ceiling(SizeClass::Micro);
        assert_eq!(r.active_class(), SizeClass::Micro);
        assert_eq!(r.ceiling(), SizeClass::Micro);
    }

    #[test]
    fn invalid_threshold_rejected() {
        let err = SizeClassRegistry::new(SizeClassRegistryConfig {
            capacities: BTreeMap::new(),
            promotion_threshold: 0.0,
            ceiling: SizeClass::XLarge,
            initial_active: SizeClass::Micro,
        })
        .unwrap_err();
        assert_eq!(err, RegistryError::InvalidThreshold(0.0));
    }

    #[test]
    fn initial_above_ceiling_rejected() {
        let err = SizeClassRegistry::new(SizeClassRegistryConfig {
            capacities: BTreeMap::new(),
            promotion_threshold: 0.75,
            ceiling: SizeClass::Micro,
            initial_active: SizeClass::Large,
        })
        .unwrap_err();
        assert_eq!(
            err,
            RegistryError::InitialAboveCeiling {
                initial: SizeClass::Large,
                ceiling: SizeClass::Micro,
            }
        );
    }

    #[test]
    fn minted_class_recoverable() {
        let mut r = tiny_registry();
        r.register(&envelope("x", SizeClass::Micro)).unwrap();
        assert_eq!(
            r.minted_class(&EnvelopeId::new("x")),
            Some(SizeClass::Micro)
        );
        assert_eq!(r.minted_class(&EnvelopeId::new("nope")), None);
    }

    #[test]
    fn default_capacity_used_when_no_override() {
        let r = SizeClassRegistry::new(SizeClassRegistryConfig::default()).unwrap();
        assert_eq!(
            r.capacity_of(SizeClass::Micro),
            SizeClass::Micro.default_capacity()
        );
    }
}
