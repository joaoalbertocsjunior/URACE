//! UCR↔USD exchange rate — single source of truth for token-to-fiat conversion.
//!
//! The MVP default rate is 1 UCR = $0.001.  Operators can override this via config
//! by setting the `"ucr_to_usd_rate"` key in the runtime config map.
//!
//! All cost calculations that need to convert UCR to USD (or vice-versa) must go
//! through `UcrUsdRate` to ensure a consistent rate across the system.

use std::collections::HashMap;
use urace_config::PegConfig;

/// MVP default exchange rate: 1 UCR = $0.001.
///
/// Deprecated: peg is now defined by `PegConfig::lightning_sats_per_ucr_unit` and
/// `PegConfig::stablecoin_units_per_ucr_unit`. This constant is kept only for
/// USD-denominated cost display paths that have not yet been migrated.
#[deprecated(
    since = "0.10.0",
    note = "use PegConfig fields via ucr_unit_to_sats / ucr_unit_to_stablecoin"
)]
pub const UCR_TO_USD_DEFAULT: f64 = 0.001;

/// UCR↔USD exchange rate holder.
///
/// Loaded once from the operator config map and injected into every component
/// that needs to convert between UCR units and USD.
#[derive(Debug, Clone)]
pub struct UcrUsdRate {
    /// USD value of 1 UCR (e.g. 0.001 means 1 UCR = $0.001).
    pub rate: f64,
    /// Where the rate was loaded from: `"config"` or `"default"`.
    pub source: &'static str,
}

impl UcrUsdRate {
    /// Load the rate from an operator config map.
    ///
    /// Reads the `"ucr_to_usd_rate"` key; if absent or non-numeric, falls back
    /// to [`UCR_TO_USD_DEFAULT`] and sets `source = "default"`.
    #[allow(deprecated)]
    pub fn from_config(map: &HashMap<String, serde_json::Value>) -> Self {
        match map
            .get("ucr_to_usd_rate")
            .and_then(|v| v.as_f64())
            .filter(|&r| r > 0.0)
        {
            Some(r) => UcrUsdRate {
                rate: r,
                source: "config",
            },
            None => UcrUsdRate {
                rate: UCR_TO_USD_DEFAULT,
                source: "default",
            },
        }
    }

    /// Convert a UCR amount (in smallest units, 1 UCR = 10^8 units) to USD.
    ///
    /// Example: `ucr_to_usd(100_000_000)` at the default rate = $0.001.
    pub fn ucr_to_usd(&self, ucr_amount: u64) -> f64 {
        // Convert from smallest units to whole UCR, then apply rate.
        let ucr_whole = ucr_amount as f64 / 1e8;
        ucr_whole * self.rate
    }

    /// Convert a USD amount to UCR in smallest units (1 UCR = 10^8 units).
    ///
    /// Returns 0 if `self.rate` is zero or the result would overflow `u64`.
    ///
    /// Example: `usd_to_ucr(0.001)` at the default rate = 100_000_000 (1 UCR).
    pub fn usd_to_ucr(&self, usd: f64) -> u64 {
        if self.rate <= 0.0 || usd < 0.0 {
            return 0;
        }
        // whole UCR = usd / rate, then multiply by 10^8 to get smallest units.
        let ucr_whole = usd / self.rate;
        let ucr_units = ucr_whole * 1e8;
        if ucr_units > u64::MAX as f64 {
            return u64::MAX;
        }
        ucr_units as u64
    }
}

impl Default for UcrUsdRate {
    fn default() -> Self {
        #[allow(deprecated)]
        UcrUsdRate {
            rate: UCR_TO_USD_DEFAULT,
            source: "default",
        }
    }
}

/// Return the number of Lightning satoshis per UCR base unit from the peg config.
///
/// At the default peg (1:1), one UCR base unit settles as one satoshi.
pub fn ucr_unit_to_sats(peg: &PegConfig) -> u64 {
    peg.lightning_sats_per_ucr_unit
}

/// Return the number of stablecoin smallest units per UCR base unit from the peg config.
///
/// For USDC (6 decimals), `stablecoin_units_per_ucr_unit = 1` means 1 UCR base unit = 1 μUSDC.
pub fn ucr_unit_to_stablecoin(peg: &PegConfig) -> u64 {
    peg.stablecoin_units_per_ucr_unit
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use urace_config::{PegConfig, PegRail};

    fn map(pairs: &[(&str, serde_json::Value)]) -> HashMap<String, serde_json::Value> {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn from_config_uses_default_when_key_absent() {
        let r = UcrUsdRate::from_config(&map(&[]));
        assert_eq!(r.source, "default");
        #[allow(deprecated)]
        let expected = UCR_TO_USD_DEFAULT;
        assert!((r.rate - expected).abs() < 1e-15);
    }

    #[test]
    fn from_config_reads_key() {
        let r = UcrUsdRate::from_config(&map(&[("ucr_to_usd_rate", json!(0.005))]));
        assert_eq!(r.source, "config");
        assert!((r.rate - 0.005).abs() < 1e-15);
    }

    #[test]
    fn from_config_falls_back_on_zero_rate() {
        // A rate of 0.0 is invalid; fall back to default.
        let r = UcrUsdRate::from_config(&map(&[("ucr_to_usd_rate", json!(0.0))]));
        assert_eq!(r.source, "default");
    }

    #[test]
    fn from_config_falls_back_on_non_numeric() {
        let r = UcrUsdRate::from_config(&map(&[("ucr_to_usd_rate", json!("not-a-number"))]));
        assert_eq!(r.source, "default");
    }

    #[test]
    fn ucr_to_usd_one_ucr_at_default_rate() {
        let r = UcrUsdRate::default();
        // 1 UCR = 10^8 smallest units; at $0.001/UCR → $0.001
        let usd = r.ucr_to_usd(100_000_000);
        assert!((usd - 0.001).abs() < 1e-12, "expected 0.001, got {usd}");
    }

    #[test]
    fn ucr_to_usd_zero() {
        let r = UcrUsdRate::default();
        assert_eq!(r.ucr_to_usd(0), 0.0);
    }

    #[test]
    fn usd_to_ucr_round_trip() {
        let r = UcrUsdRate::default();
        // $0.001 → 1 UCR → 10^8 units
        let units = r.usd_to_ucr(0.001);
        assert_eq!(units, 100_000_000);
    }

    #[test]
    fn usd_to_ucr_zero_usd() {
        let r = UcrUsdRate::default();
        assert_eq!(r.usd_to_ucr(0.0), 0);
    }

    #[test]
    fn usd_to_ucr_negative_returns_zero() {
        let r = UcrUsdRate::default();
        assert_eq!(r.usd_to_ucr(-1.0), 0);
    }

    #[test]
    fn custom_rate_round_trip() {
        let r = UcrUsdRate {
            rate: 0.01, // 1 UCR = $0.01
            source: "config",
        };
        // $1.00 / $0.01 = 100 UCR = 100 * 10^8 units
        let units = r.usd_to_ucr(1.0);
        assert_eq!(units, 100 * 100_000_000);
        // Convert back
        let usd = r.ucr_to_usd(units);
        assert!((usd - 1.0).abs() < 1e-9, "round-trip failed: {usd}");
    }

    // ── Peg-aware conversion tests ────────────────────────────────────────────

    #[test]
    fn ucr_unit_to_sats_uses_peg_config() {
        let peg = PegConfig {
            lightning_sats_per_ucr_unit: 5,
            ..PegConfig::default()
        };
        assert_eq!(ucr_unit_to_sats(&peg), 5);
    }

    #[test]
    fn ucr_unit_to_sats_default_is_one() {
        assert_eq!(ucr_unit_to_sats(&PegConfig::default()), 1);
    }

    #[test]
    fn ucr_unit_to_stablecoin_uses_peg_config() {
        let peg = PegConfig {
            stablecoin_units_per_ucr_unit: 100,
            ..PegConfig::default()
        };
        assert_eq!(ucr_unit_to_stablecoin(&peg), 100);
    }

    #[test]
    fn ucr_unit_to_stablecoin_default_is_one() {
        assert_eq!(ucr_unit_to_stablecoin(&PegConfig::default()), 1);
    }

    #[test]
    fn peg_config_preferred_rail_both() {
        let peg = PegConfig {
            preferred_rail: PegRail::Both,
            ..PegConfig::default()
        };
        assert_eq!(peg.preferred_rail, PegRail::Both);
    }
}
