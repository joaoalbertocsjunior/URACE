use serde::{Deserialize, Serialize};

/// Dual-rail scope tag. Chosen at mint time; irreversible per asset ID.
///
/// `Required` assets settle on the economy rail (UCR). `MetaOnly` assets
/// are free to consume in both modes and never settle in UCR.
///
/// Composition is **taint-driven**: any `Required` fragment taints the
/// whole composition to `Required`. See `EconomyScope::max`.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "snake_case")]
pub enum EconomyScope {
    /// Commons tier. Free to consume by both opt-in and opt-out nodes.
    /// Never mints UCR; earns reputation + vUCR-meta only.
    MetaOnly,
    /// Default. Economy-rail asset: consumable by opt-in nodes only.
    /// Participates in acceptance-reward mint, relay fees, redemption.
    #[default]
    Required,
}

impl EconomyScope {
    /// Composition rule: `Required` dominates `MetaOnly`.
    /// One `Required` fragment taints the whole composition.
    #[must_use]
    pub const fn max(self, other: Self) -> Self {
        match (self, other) {
            (Self::Required, _) | (_, Self::Required) => Self::Required,
            _ => Self::MetaOnly,
        }
    }

    /// True when this scope requires `economy_enabled` on the consuming node.
    #[must_use]
    pub const fn requires_economy(self) -> bool {
        matches!(self, Self::Required)
    }

    /// Stable short tag for logs and ledger records.
    #[must_use]
    pub const fn tag(self) -> &'static str {
        match self {
            Self::Required => "required",
            Self::MetaOnly => "meta_only",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_required() {
        assert_eq!(EconomyScope::default(), EconomyScope::Required);
    }

    #[test]
    fn max_taints_to_required() {
        use EconomyScope::{MetaOnly, Required};
        assert_eq!(Required.max(MetaOnly), Required);
        assert_eq!(MetaOnly.max(Required), Required);
        assert_eq!(MetaOnly.max(MetaOnly), MetaOnly);
        assert_eq!(Required.max(Required), Required);
    }

    #[test]
    fn requires_economy_only_for_required() {
        assert!(EconomyScope::Required.requires_economy());
        assert!(!EconomyScope::MetaOnly.requires_economy());
    }

    #[test]
    fn serde_roundtrip_snake_case() {
        let required = serde_json::to_string(&EconomyScope::Required).unwrap();
        let meta = serde_json::to_string(&EconomyScope::MetaOnly).unwrap();
        assert_eq!(required, "\"required\"");
        assert_eq!(meta, "\"meta_only\"");
        let r: EconomyScope = serde_json::from_str("\"required\"").unwrap();
        let m: EconomyScope = serde_json::from_str("\"meta_only\"").unwrap();
        assert_eq!(r, EconomyScope::Required);
        assert_eq!(m, EconomyScope::MetaOnly);
    }

    #[test]
    fn tag_stable() {
        assert_eq!(EconomyScope::Required.tag(), "required");
        assert_eq!(EconomyScope::MetaOnly.tag(), "meta_only");
    }

    #[test]
    fn ord_meta_before_required() {
        assert!(EconomyScope::MetaOnly < EconomyScope::Required);
    }
}
