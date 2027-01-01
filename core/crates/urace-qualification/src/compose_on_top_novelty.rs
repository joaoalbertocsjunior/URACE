//! E8 — Compose-on-top novelty gate.
//!
//! A derived artifact whose inputs include any `SourceProvenance::BorrowedRequired`
//! source must clear ALL three deltas to be mint-eligible:
//! `loc_delta ≥ novelty_min_loc` AND
//! `api_surface_delta ≥ novelty_min_api` AND
//! `aps_delta ≥ novelty_min_aps`.
//!
//! Fail → direct laundering rejection. Thin wrappers on paid work are blocked.
//!
//! When no input is `BorrowedRequired` the gate is a no-op: pure MetaOnly or
//! RebuiltExecutor/RebuiltEscrow derivations pass through.

use thiserror::Error;
use urace_config::NoveltyGateConfig;
use urace_types::SourceProvenance;

/// Deltas measured between the derived artifact and the strictest baseline
/// input (typically the borrowed input that supplied the paid work).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NoveltyInput {
    pub loc_delta: i64,
    pub api_surface_delta: i64,
    pub aps_delta: f64,
}

#[derive(Debug, Error, PartialEq, Clone)]
pub enum NoveltyGateError {
    #[error(
        "compose-on-top laundering refused: loc_delta={loc_delta} (need ≥ {min_loc}), \
         api_surface_delta={api_delta} (need ≥ {min_api}), aps_delta={aps_delta} (need ≥ {min_aps})"
    )]
    InsufficientNovelty {
        loc_delta: i64,
        min_loc: u32,
        api_delta: i64,
        min_api: u32,
        aps_delta: f64,
        min_aps: f64,
    },
}

/// `true` when the input set includes at least one strictly-tainted Required
/// source. Falls through to no-op gating otherwise.
#[must_use]
pub fn requires_novelty_gate<I: IntoIterator<Item = SourceProvenance>>(inputs: I) -> bool {
    inputs.into_iter().any(|p| p.is_tainted_required())
}

/// Apply the novelty gate when at least one input is `BorrowedRequired`.
///
/// Non-tainted compositions pass through unchanged. A single failing
/// delta is enough to refuse the mint.
pub fn check_compose_on_top_novelty<I: IntoIterator<Item = SourceProvenance>>(
    cfg: &NoveltyGateConfig,
    inputs: I,
    deltas: &NoveltyInput,
) -> Result<(), NoveltyGateError> {
    if !requires_novelty_gate(inputs) {
        return Ok(());
    }
    let loc_ok = deltas.loc_delta >= i64::from(cfg.novelty_min_loc);
    let api_ok = deltas.api_surface_delta >= i64::from(cfg.novelty_min_api);
    let aps_ok = deltas.aps_delta >= cfg.novelty_min_aps;
    if loc_ok && api_ok && aps_ok {
        Ok(())
    } else {
        Err(NoveltyGateError::InsufficientNovelty {
            loc_delta: deltas.loc_delta,
            min_loc: cfg.novelty_min_loc,
            api_delta: deltas.api_surface_delta,
            min_api: cfg.novelty_min_api,
            aps_delta: deltas.aps_delta,
            min_aps: cfg.novelty_min_aps,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn passing_deltas() -> NoveltyInput {
        let cfg = NoveltyGateConfig::default();
        NoveltyInput {
            loc_delta: i64::from(cfg.novelty_min_loc),
            api_surface_delta: i64::from(cfg.novelty_min_api),
            aps_delta: cfg.novelty_min_aps,
        }
    }

    #[test]
    fn e8_no_tainted_input_passes_regardless_of_deltas() {
        let cfg = NoveltyGateConfig::default();
        let zero = NoveltyInput {
            loc_delta: 0,
            api_surface_delta: 0,
            aps_delta: 0.0,
        };
        let inputs = [
            SourceProvenance::MintedFree,
            SourceProvenance::RebuiltExecutor,
        ];
        assert!(check_compose_on_top_novelty(&cfg, inputs, &zero).is_ok());
    }

    #[test]
    fn e8_tainted_input_at_thresholds_passes() {
        let cfg = NoveltyGateConfig::default();
        let d = passing_deltas();
        let inputs = [SourceProvenance::BorrowedRequired];
        assert!(check_compose_on_top_novelty(&cfg, inputs, &d).is_ok());
    }

    #[test]
    fn e8_tainted_input_all_deltas_zero_rejected() {
        let cfg = NoveltyGateConfig::default();
        let zero = NoveltyInput {
            loc_delta: 0,
            api_surface_delta: 0,
            aps_delta: 0.0,
        };
        let inputs = [SourceProvenance::BorrowedRequired];
        let got = check_compose_on_top_novelty(&cfg, inputs, &zero);
        assert!(matches!(
            got,
            Err(NoveltyGateError::InsufficientNovelty { .. })
        ));
    }

    #[test]
    fn e8_loc_below_threshold_alone_fails() {
        let cfg = NoveltyGateConfig::default();
        let mut d = passing_deltas();
        d.loc_delta = i64::from(cfg.novelty_min_loc) - 1;
        let inputs = [SourceProvenance::BorrowedRequired];
        assert!(check_compose_on_top_novelty(&cfg, inputs, &d).is_err());
    }

    #[test]
    fn e8_api_below_threshold_alone_fails() {
        let cfg = NoveltyGateConfig::default();
        let mut d = passing_deltas();
        d.api_surface_delta = i64::from(cfg.novelty_min_api) - 1;
        let inputs = [SourceProvenance::BorrowedRequired];
        assert!(check_compose_on_top_novelty(&cfg, inputs, &d).is_err());
    }

    #[test]
    fn e8_aps_below_threshold_alone_fails() {
        let cfg = NoveltyGateConfig::default();
        let mut d = passing_deltas();
        d.aps_delta = cfg.novelty_min_aps - 0.01;
        let inputs = [SourceProvenance::BorrowedRequired];
        assert!(check_compose_on_top_novelty(&cfg, inputs, &d).is_err());
    }

    #[test]
    fn e8_mixed_inputs_with_any_borrowed_triggers_gate() {
        let cfg = NoveltyGateConfig::default();
        let zero = NoveltyInput {
            loc_delta: 0,
            api_surface_delta: 0,
            aps_delta: 0.0,
        };
        let inputs = [
            SourceProvenance::MintedFree,
            SourceProvenance::RebuiltExecutor,
            SourceProvenance::BorrowedRequired,
        ];
        assert!(check_compose_on_top_novelty(&cfg, inputs, &zero).is_err());
    }

    #[test]
    fn e8_requires_novelty_gate_predicate() {
        assert!(!requires_novelty_gate([SourceProvenance::MintedFree]));
        assert!(!requires_novelty_gate([
            SourceProvenance::MintedPaid,
            SourceProvenance::RebuiltEscrow,
        ]));
        assert!(requires_novelty_gate([
            SourceProvenance::MintedFree,
            SourceProvenance::BorrowedRequired,
        ]));
    }

    #[test]
    fn e8_governable_thresholds_respected() {
        let strict = NoveltyGateConfig {
            novelty_min_loc: 1000,
            novelty_min_api: 50,
            novelty_min_aps: 0.9,
        };
        let d = passing_deltas(); // defaults — much less than strict
        let inputs = [SourceProvenance::BorrowedRequired];
        assert!(check_compose_on_top_novelty(&strict, inputs, &d).is_err());
    }
}
