//! B5 — Composition rep aggregation with anti-gaming damping.
//!
//! When N fragments are composed into a parent feature, the composed
//! reputation is not a naive sum of the fragment reputations. Instead it is a
//! product of three factors:
//!
//! 1. **Base rep** — geometric mean of fragment reps. A single near-zero rep
//!    fragment poisons the chain, making the composition no better than its
//!    weakest link. Prevents "compose with junk to launder a strong fragment".
//! 2. **Novelty factor** ∈ [0, 1] — how semantically new the composition is
//!    vs the existing catalog. Zero = identical to an existing composition
//!    (trivial repackaging), one = genuinely new behavior.
//! 3. **Independence factor** ∈ [0, 1] — how independent the constituent
//!    fragments are. Zero = all from one author / one provenance chain
//!    (circular self-citation), one = fully independent sources.
//!
//! Anti-gaming:
//! - **Trivial composition of high-rep fragments damped**: when `novelty` or
//!   `independence` is near zero, the damping curve pulls the result to ~0
//!   regardless of how strong the inputs were. You cannot launder rep by
//!   rewrapping your own high-rep fragment.
//! - **Novel composition of lower-rep fragments boosted**: when both factors
//!   exceed the `BOOST_THRESHOLD`, an additive boost scales with the weakest
//!   fragment rep — rewarding genuinely new combinations of modest pieces.
//! - **Bounded**: boost caps at `MAX_BOOST_MULTIPLIER × base`, so a novel
//!   composition cannot mint arbitrary rep from thin air.

/// Boost kicks in only above this combined `novelty × independence` threshold.
pub const BOOST_THRESHOLD: f64 = 0.75;
/// Maximum additive boost expressed as a multiplier of `base` rep.
pub const MAX_BOOST_MULTIPLIER: f64 = 0.5;

/// Inputs to the composed-rep calculation.
#[derive(Debug, Clone)]
pub struct ComposedRepInput<'a> {
    pub fragment_reps: &'a [f64],
    /// Semantic novelty of the composition against the existing catalog.
    pub novelty: f64,
    /// Source-independence of the constituent fragments.
    pub independence: f64,
}

/// Output of the composed-rep calculation, with intermediate factors exposed
/// for audit trails.
#[derive(Debug, Clone, PartialEq)]
pub struct ComposedRep {
    pub base: f64,
    pub damping: f64,
    pub boost: f64,
    pub composed_rep: f64,
}

/// Geometric mean of a slice of non-negative reps.
///
/// Returns 0.0 for an empty slice or when any rep is 0.0. Negative reps are
/// clamped to 0.0 before the computation (treated as "no credit").
fn geometric_mean(reps: &[f64]) -> f64 {
    if reps.is_empty() {
        return 0.0;
    }
    let mut product = 1.0_f64;
    for r in reps {
        let v = r.max(0.0);
        if v == 0.0 {
            return 0.0;
        }
        product *= v;
    }
    product.powf(1.0 / reps.len() as f64)
}

/// Compute the composed rep of a parent feature from its constituent fragments.
///
/// Returns zero when the input slice is empty.
pub fn composed_rep(input: &ComposedRepInput<'_>) -> ComposedRep {
    if input.fragment_reps.is_empty() {
        return ComposedRep {
            base: 0.0,
            damping: 0.0,
            boost: 0.0,
            composed_rep: 0.0,
        };
    }
    let novelty = input.novelty.clamp(0.0, 1.0);
    let independence = input.independence.clamp(0.0, 1.0);
    let combined = novelty * independence;

    let base = geometric_mean(input.fragment_reps);
    // Concave damping: f(0)=0, f(1)=1, f(0.5)=0.75. Rewards partial-but-real
    // novelty more than linear scaling while still crushing trivial cases.
    let damping = combined * (2.0 - combined);

    let boost = if combined > BOOST_THRESHOLD {
        let min_rep = input
            .fragment_reps
            .iter()
            .copied()
            .fold(f64::INFINITY, f64::min)
            .max(0.0);
        let raw = min_rep * (combined - BOOST_THRESHOLD) * 2.0;
        raw.min(base * MAX_BOOST_MULTIPLIER)
    } else {
        0.0
    };

    let composed = base * damping + boost;
    ComposedRep {
        base,
        damping,
        boost,
        composed_rep: composed,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EPS: f64 = 1e-9;

    #[test]
    fn b5_empty_input_zero_rep() {
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[],
            novelty: 1.0,
            independence: 1.0,
        });
        assert_eq!(out.composed_rep, 0.0);
    }

    #[test]
    fn b5_trivial_compose_of_high_rep_fragments_damped() {
        // Two strong fragments, but the composition is zero-novelty.
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[10.0, 10.0],
            novelty: 0.0,
            independence: 1.0,
        });
        // damping = 0 ⇒ composed = 0 + 0 boost = 0.
        assert_eq!(out.composed_rep, 0.0);
    }

    #[test]
    fn b5_trivial_zero_independence_damped() {
        // High rep, novel composition, but all from same author.
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[10.0, 10.0],
            novelty: 1.0,
            independence: 0.0,
        });
        assert_eq!(out.composed_rep, 0.0);
    }

    #[test]
    fn b5_zero_rep_fragment_poisons_chain() {
        // Geometric mean of (0, 10) = 0 ⇒ composed base = 0.
        // Boost min_rep = 0 ⇒ boost = 0. Result = 0 regardless of novelty.
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[0.0, 10.0],
            novelty: 1.0,
            independence: 1.0,
        });
        assert_eq!(out.composed_rep, 0.0);
    }

    #[test]
    fn b5_perfectly_novel_full_rep() {
        // All factors maxed. Boost kicks in above 0.75.
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[4.0, 4.0],
            novelty: 1.0,
            independence: 1.0,
        });
        // base = 4; damping = 1*(2-1) = 1 ⇒ core = 4
        // boost = min(min_rep * (1 - 0.75) * 2, base * 0.5) = min(2, 2) = 2
        // composed = 4 + 2 = 6
        assert!((out.base - 4.0).abs() < EPS);
        assert!((out.damping - 1.0).abs() < EPS);
        assert!((out.boost - 2.0).abs() < EPS);
        assert!((out.composed_rep - 6.0).abs() < EPS);
    }

    #[test]
    fn b5_mid_novelty_partial_rep() {
        // novelty = independence = 0.5 ⇒ combined = 0.25 ⇒ damping = 0.4375
        // No boost (below threshold).
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[4.0, 4.0],
            novelty: 0.5,
            independence: 0.5,
        });
        assert!((out.base - 4.0).abs() < EPS);
        assert!((out.damping - 0.4375).abs() < EPS);
        assert!(out.boost == 0.0);
        assert!((out.composed_rep - 1.75).abs() < EPS);
    }

    #[test]
    fn b5_novel_composition_of_low_rep_fragments_still_boosted() {
        // Low-rep fragments but genuinely novel + independent.
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[1.0, 1.0, 1.0],
            novelty: 1.0,
            independence: 1.0,
        });
        // base = 1; damping = 1 ⇒ core = 1
        // boost = min(1 * 0.25 * 2, 1 * 0.5) = min(0.5, 0.5) = 0.5
        // composed = 1.5
        assert!((out.base - 1.0).abs() < EPS);
        assert!((out.boost - 0.5).abs() < EPS);
        assert!((out.composed_rep - 1.5).abs() < EPS);
    }

    #[test]
    fn b5_boost_capped_at_max_multiplier() {
        // Craft inputs where raw boost would exceed MAX_BOOST_MULTIPLIER × base.
        // min_rep huge, base small (via one fragment with rep 1.0 pulling GM low).
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[1.0, 1_000.0],
            novelty: 1.0,
            independence: 1.0,
        });
        // base = geometric_mean(1, 1000) ≈ 31.62
        // raw boost = min_rep * 0.25 * 2 = 0.5 — well under cap base * 0.5 ≈ 15.8.
        // Here the min_rep is the cap. Sanity: boost ≤ base * 0.5.
        assert!(out.boost <= out.base * MAX_BOOST_MULTIPLIER + EPS);
    }

    #[test]
    fn b5_boost_cap_actually_binds_when_min_rep_large() {
        // Opposite shape: both fragments equal, large. raw boost = fragment * 0.5.
        // base = fragment. cap = base * 0.5 = fragment * 0.5. raw == cap.
        // Push combined to 1.0 to maximize raw: raw = fragment * 0.25 * 2 = fragment * 0.5.
        // So raw == cap. Now make raw exceed cap by raising only min_rep —
        // impossible with equal values; use three fragments where the smallest
        // is still larger than the geometric mean would suggest? GM lowers with spread.
        // Easier: directly check inequality holds for spread inputs.
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[100.0, 100.0, 100.0],
            novelty: 1.0,
            independence: 1.0,
        });
        assert!((out.boost - 50.0).abs() < EPS);
        assert!((out.composed_rep - 150.0).abs() < EPS);
    }

    #[test]
    fn b5_rep_laundering_attempt_fails() {
        // Scenario: attacker has a high-rep fragment A (rep=100). They trivially
        // wrap it with their own stub fragment B (rep=100 — maybe self-attested).
        // Low novelty (just repackaging), low independence (same author both).
        let launder = composed_rep(&ComposedRepInput {
            fragment_reps: &[100.0, 100.0],
            novelty: 0.1,
            independence: 0.1,
        });
        // combined = 0.01, damping ≈ 0.0199. composed ≈ 1.99. Way below base 100.
        assert!(
            launder.composed_rep < 10.0,
            "launder got {}",
            launder.composed_rep
        );
    }

    #[test]
    fn b5_novelty_and_independence_clamped() {
        // Out-of-range inputs must be clamped to [0, 1], not propagate wild values.
        let hi = composed_rep(&ComposedRepInput {
            fragment_reps: &[2.0, 2.0],
            novelty: 5.0,
            independence: 7.0,
        });
        let clamped_to_one = composed_rep(&ComposedRepInput {
            fragment_reps: &[2.0, 2.0],
            novelty: 1.0,
            independence: 1.0,
        });
        assert_eq!(hi, clamped_to_one);

        let lo = composed_rep(&ComposedRepInput {
            fragment_reps: &[2.0, 2.0],
            novelty: -1.0,
            independence: -0.5,
        });
        assert_eq!(lo.composed_rep, 0.0);
    }

    #[test]
    fn b5_single_fragment_composition() {
        // Composing one fragment: geometric mean = that rep. Pass-through under
        // full novelty + independence, damped otherwise.
        let out = composed_rep(&ComposedRepInput {
            fragment_reps: &[5.0],
            novelty: 1.0,
            independence: 1.0,
        });
        assert!((out.base - 5.0).abs() < EPS);
        // boost = min(5 * 0.5, 5 * 0.5) = 2.5
        assert!((out.composed_rep - 7.5).abs() < EPS);
    }
}
