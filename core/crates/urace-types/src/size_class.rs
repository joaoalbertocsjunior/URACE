//! `SizeClass` — immutable size tier for meta-logic envelopes and purchase records.
//!
//! The runtime groups capability envelopes into size buckets so pricing,
//! occupancy accounting, and promotion can run against a fixed, ordered
//! set of tiers. Every envelope is minted into exactly one `SizeClass`
//! and that class is immutable for the envelope's lifetime. Delivery and
//! purchase records must carry the envelope's class as of the moment the
//! record is bound so that cross-class substitution is detectable.
//!
//! Enum ordering matters: variants are declared in strict ascending order
//! so `SizeClass::next()` / `.cmp()` yield a total order on tier size and
//! governance ceiling overrides can be expressed as "no tier above X".

use serde::{Deserialize, Serialize};

/// Ordered size tier. Comparisons and `next()` follow enum declaration order.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum SizeClass {
    /// Micro: trivial capability (single function, < 32 LoC, no deps).
    Micro,
    /// Small: single-file capability with light deps.
    Small,
    /// Medium: multi-file capability or small module.
    Medium,
    /// Large: cross-module capability with meaningful surface area.
    Large,
    /// XLarge: whole-crate or near-whole-crate capability.
    XLarge,
}

impl SizeClass {
    /// Nominal capacity (number of envelopes) a class holds before it is
    /// considered a candidate for promotion. These are reference capacities
    /// callers can override via `SizeClassRegistryConfig::capacities`.
    pub const DEFAULT_CAPACITIES: [(SizeClass, u64); 5] = [
        (SizeClass::Micro, 10_000),
        (SizeClass::Small, 2_000),
        (SizeClass::Medium, 500),
        (SizeClass::Large, 100),
        (SizeClass::XLarge, 20),
    ];

    /// Return the next-larger `SizeClass`, or `None` for `XLarge`.
    pub fn next(self) -> Option<Self> {
        match self {
            SizeClass::Micro => Some(SizeClass::Small),
            SizeClass::Small => Some(SizeClass::Medium),
            SizeClass::Medium => Some(SizeClass::Large),
            SizeClass::Large => Some(SizeClass::XLarge),
            SizeClass::XLarge => None,
        }
    }

    /// Return the default capacity for this class; used when the registry
    /// has no custom `capacities` map configured.
    pub fn default_capacity(self) -> u64 {
        Self::DEFAULT_CAPACITIES
            .iter()
            .find_map(|(c, cap)| if *c == self { Some(*cap) } else { None })
            .expect("DEFAULT_CAPACITIES covers every variant")
    }

    /// Stable short label for logs / metrics labels.
    pub fn label(self) -> &'static str {
        match self {
            SizeClass::Micro => "micro",
            SizeClass::Small => "small",
            SizeClass::Medium => "medium",
            SizeClass::Large => "large",
            SizeClass::XLarge => "xlarge",
        }
    }
}

impl std::fmt::Display for SizeClass {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.label())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_is_ascending() {
        assert!(SizeClass::Micro < SizeClass::Small);
        assert!(SizeClass::Small < SizeClass::Medium);
        assert!(SizeClass::Medium < SizeClass::Large);
        assert!(SizeClass::Large < SizeClass::XLarge);
    }

    #[test]
    fn next_terminates_at_xlarge() {
        assert_eq!(SizeClass::Micro.next(), Some(SizeClass::Small));
        assert_eq!(SizeClass::Large.next(), Some(SizeClass::XLarge));
        assert_eq!(SizeClass::XLarge.next(), None);
    }

    #[test]
    fn default_capacities_strictly_descending() {
        let caps: Vec<u64> = [
            SizeClass::Micro,
            SizeClass::Small,
            SizeClass::Medium,
            SizeClass::Large,
            SizeClass::XLarge,
        ]
        .iter()
        .map(|c| c.default_capacity())
        .collect();
        for w in caps.windows(2) {
            assert!(w[0] > w[1], "capacities must strictly descend: {caps:?}");
        }
    }

    #[test]
    fn labels_are_stable() {
        assert_eq!(SizeClass::Micro.label(), "micro");
        assert_eq!(SizeClass::XLarge.label(), "xlarge");
    }

    #[test]
    fn serde_round_trip_snake_case() {
        let s = serde_json::to_string(&SizeClass::XLarge).unwrap();
        assert_eq!(s, "\"x_large\"");
        let back: SizeClass = serde_json::from_str("\"medium\"").unwrap();
        assert_eq!(back, SizeClass::Medium);
    }
}
