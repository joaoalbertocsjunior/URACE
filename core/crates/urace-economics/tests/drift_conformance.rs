//! Drift #J — conformance test-vector harness + replay-determinism proptest.
//!
//! This integration test is the Rust-side harness for
//! `../../../urace-conformance/vectors/drift/drift.json`. It parses the
//! on-disk JSON vector set directly (no dep on `urace-conformance` — that
//! crate keeps its "domain crates depend inward" invariant), drives
//! `DriftBondLedger` + `DriftMarket` + `DriftGuardConfig` through each
//! payload kind, and asserts the ledger's observed outcome matches the
//! vector's expected outcome. A proptest at the tail replays random op
//! sequences on two independent ledgers and asserts byte-identical final
//! metrics snapshots — the replay-determinism invariant that Drift #F's
//! HMAC chain depends on.

use proptest::prelude::*;
use serde::Deserialize;
use std::path::PathBuf;
use urace_config::{CapabilityClass, DriftGuardConfig, ProfileLabel};
use urace_economics::{BondState, DriftBondError, DriftBondLedger, DriftBondOutcome, DriftMarket};

#[derive(Debug, Deserialize)]
struct VectorSet {
    name: String,
    format_version: u32,
    vectors: Vec<Vector>,
}

#[derive(Debug, Deserialize)]
struct Vector {
    id: String,
    #[allow(dead_code)]
    category: String,
    #[allow(dead_code)]
    description: String,
    payload: serde_json::Value,
}

fn load_drift_vectors() -> VectorSet {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .join("urace-conformance/vectors/drift/drift.json");
    let bytes = std::fs::read(&path).unwrap_or_else(|e| panic!("read {path:?}: {e}"));
    serde_json::from_slice(&bytes).expect("parse drift.json")
}

fn parse_profile(s: &str) -> ProfileLabel {
    match s {
        "conservative" => ProfileLabel::Conservative,
        "balanced" => ProfileLabel::Balanced,
        "exploratory" => ProfileLabel::Exploratory,
        "research" => ProfileLabel::Research,
        other => panic!("unknown profile {other}"),
    }
}

fn parse_class(s: &str) -> CapabilityClass {
    match s {
        "custody" => CapabilityClass::Custody,
        "upgrade" => CapabilityClass::Upgrade,
        "governance" => CapabilityClass::Governance,
        "consensus" => CapabilityClass::Consensus,
        "mint" => CapabilityClass::Mint,
        "peg" => CapabilityClass::Peg,
        "reserve" => CapabilityClass::Reserve,
        "execution" => CapabilityClass::Execution,
        "composition" => CapabilityClass::Composition,
        "context" => CapabilityClass::Context,
        other => panic!("unknown class {other}"),
    }
}

fn exec_vector(v: &Vector) {
    let kind = v.payload["kind"].as_str().expect("payload.kind");
    match kind {
        "post_accepts" => run_post_accepts(v),
        "post_rejects_hard_ceiling" => run_post_rejects_hard_ceiling(v),
        "post_rejects_amount_below" => run_post_rejects_amount_below(v),
        "resolve_admitted" => run_resolve_admitted(v),
        "resolve_warn_only" => run_resolve_warn_only(v),
        "resolve_bond_covered" => run_resolve_bond_covered(v),
        "resolve_shortfall" => run_resolve_shortfall(v),
        "resolve_rejects_self_resolution" => run_resolve_rejects_self_resolution(v),
        "profile_comparator" => run_profile_comparator(v),
        "metrics_posts_total" => run_metrics_posts_total(v),
        "metrics_self_resolution" => run_metrics_self_resolution(v),
        other => panic!("vector {}: unknown kind {other}", v.id),
    }
}

fn run_post_accepts(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let principal = v.payload["principal"].as_str().unwrap();
    let amount = v.payload["amount_units"].as_u64().unwrap();
    led.post(class, principal, amount, 1, &cfg, &mkt)
        .unwrap_or_else(|e| panic!("vector {}: expected accept, got {e:?}", v.id));
    assert_eq!(led.len(), 1, "vector {}", v.id);
}

fn run_post_rejects_hard_ceiling(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let err = led
        .post(
            class,
            v.payload["principal"].as_str().unwrap(),
            v.payload["amount_units"].as_u64().unwrap(),
            1,
            &cfg,
            &mkt,
        )
        .unwrap_err();
    assert!(
        matches!(err, DriftBondError::HardCeiling { .. }),
        "vector {}: got {err:?}",
        v.id
    );
}

fn run_post_rejects_amount_below(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let err = led
        .post(
            parse_class(v.payload["class"].as_str().unwrap()),
            v.payload["principal"].as_str().unwrap(),
            v.payload["amount_units"].as_u64().unwrap(),
            1,
            &cfg,
            &mkt,
        )
        .unwrap_err();
    assert!(
        matches!(
            err,
            DriftBondError::AmountBelowRequired { .. }
                | DriftBondError::AmountBelowFloor { .. }
        ),
        "vector {}: got {err:?}",
        v.id
    );
}

fn post_then_resolve(v: &Vector, drift_bps: u32) -> DriftBondOutcome {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let id = led
        .post(
            class,
            v.payload["principal"].as_str().unwrap(),
            v.payload["amount_units"].as_u64().unwrap(),
            1,
            &cfg,
            &mkt,
        )
        .unwrap();
    led.resolve(id, v.payload["resolver"].as_str().unwrap(), drift_bps, &cfg)
        .unwrap()
}

fn run_resolve_admitted(v: &Vector) {
    let out = post_then_resolve(v, 0);
    assert_eq!(out, DriftBondOutcome::Admitted, "vector {}", v.id);
}

fn run_resolve_warn_only(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let warn = cfg.warn_threshold_bps[&class];
    let out = post_then_resolve(v, warn);
    assert!(
        matches!(out, DriftBondOutcome::WarnOnly { .. }),
        "vector {}: got {out:?}",
        v.id
    );
}

fn run_resolve_bond_covered(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let warn = cfg.warn_threshold_bps[&class];
    let deny = cfg.deny_threshold_bps[&class];
    let mid = (warn + deny) / 2;
    let out = post_then_resolve(v, mid);
    assert!(
        matches!(out, DriftBondOutcome::BondCovered { .. }),
        "vector {}: got {out:?}",
        v.id
    );
}

fn run_resolve_shortfall(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let deny = cfg.deny_threshold_bps[&class];
    let out = post_then_resolve(v, deny);
    assert!(
        matches!(out, DriftBondOutcome::Shortfall { .. }),
        "vector {}: got {out:?}",
        v.id
    );
}

fn run_resolve_rejects_self_resolution(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let principal = v.payload["principal"].as_str().unwrap();
    let resolver = v.payload["resolver"].as_str().unwrap();
    let id = led
        .post(
            class,
            principal,
            v.payload["amount_units"].as_u64().unwrap(),
            1,
            &cfg,
            &mkt,
        )
        .unwrap();
    let err = led.resolve(id, resolver, 0, &cfg).unwrap_err();
    assert!(
        matches!(err, DriftBondError::SelfResolution { .. }),
        "vector {}: got {err:?}",
        v.id
    );
}

fn run_profile_comparator(v: &Vector) {
    let stricter =
        DriftGuardConfig::from_profile(parse_profile(v.payload["stricter"].as_str().unwrap()));
    let looser =
        DriftGuardConfig::from_profile(parse_profile(v.payload["looser"].as_str().unwrap()));
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let field = v.payload["field"].as_str().unwrap();
    match field {
        "warn_threshold_bps" => {
            assert!(
                stricter.warn_threshold_bps[&class] <= looser.warn_threshold_bps[&class],
                "vector {}: stricter={} looser={}",
                v.id,
                stricter.warn_threshold_bps[&class],
                looser.warn_threshold_bps[&class]
            );
        }
        other => panic!("vector {}: unknown profile-comparator field {other}", v.id),
    }
}

fn run_metrics_posts_total(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let principal = v.payload["principal"].as_str().unwrap();
    let amount = v.payload["amount_units"].as_u64().unwrap();
    let repeat = v.payload["repeat"].as_u64().unwrap() as usize;
    for _ in 0..repeat {
        led.post(class, principal, amount, 1, &cfg, &mkt).unwrap();
    }
    let s = led.metrics().snapshot();
    assert_eq!(s.posts_total, repeat as u64, "vector {}", v.id);
    assert_eq!(
        s.bonded_units_total,
        amount * repeat as u64,
        "vector {}",
        v.id
    );
}

fn run_metrics_self_resolution(v: &Vector) {
    let cfg = DriftGuardConfig::from_profile(parse_profile(v.payload["profile"].as_str().unwrap()));
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let class = parse_class(v.payload["class"].as_str().unwrap());
    let principal = v.payload["principal"].as_str().unwrap();
    let id = led
        .post(
            class,
            principal,
            v.payload["amount_units"].as_u64().unwrap(),
            1,
            &cfg,
            &mkt,
        )
        .unwrap();
    let _ = led.resolve(id, principal, 0, &cfg).unwrap_err();
    let s = led.metrics().snapshot();
    assert_eq!(s.rejected_self_resolution, 1, "vector {}", v.id);
}

#[test]
fn drift_vector_set_metadata_is_valid() {
    let set = load_drift_vectors();
    assert_eq!(set.name, "drift");
    assert_eq!(set.format_version, 1);
    assert!(!set.vectors.is_empty());
    // Unique ids.
    let mut ids: Vec<&str> = set.vectors.iter().map(|v| v.id.as_str()).collect();
    ids.sort_unstable();
    for pair in ids.windows(2) {
        assert_ne!(pair[0], pair[1], "duplicate vector id: {}", pair[0]);
    }
}

#[test]
fn drift_vectors_pass_against_drift_bond_ledger() {
    let set = load_drift_vectors();
    for v in &set.vectors {
        exec_vector(v);
    }
}

// ───────── Replay-determinism proptest ─────────

#[derive(Debug, Clone)]
enum Op {
    Post {
        class_ix: u8,
        amount_shift: u8,
    },
    Resolve {
        bond_ix: u8,
        drift_bps: u32,
    },
}

fn op_strategy() -> impl Strategy<Value = Op> {
    prop_oneof![
        (0u8..3, 0u8..6).prop_map(|(class_ix, amount_shift)| Op::Post {
            class_ix,
            amount_shift,
        }),
        (0u8..16, 0u32..15_000).prop_map(|(bond_ix, drift_bps)| Op::Resolve {
            bond_ix,
            drift_bps,
        }),
    ]
}

fn run_sequence(ops: &[Op]) -> (urace_economics::DriftMetricsSnapshot, Vec<BondState>) {
    let cfg = DriftGuardConfig::from_profile(ProfileLabel::Balanced);
    let mkt = DriftMarket::new();
    let mut led = DriftBondLedger::new();
    let bondable_classes = [
        CapabilityClass::Execution,
        CapabilityClass::Composition,
        CapabilityClass::Context,
    ];
    let mut bond_ids: Vec<u64> = Vec::new();
    for op in ops {
        match op {
            Op::Post {
                class_ix,
                amount_shift,
            } => {
                let class = bondable_classes[*class_ix as usize % bondable_classes.len()];
                let amount: u64 = 1_000_000u64.saturating_mul(1 << (*amount_shift as u64).min(5));
                if let Ok(id) = led.post(class, "alice", amount, 1, &cfg, &mkt) {
                    bond_ids.push(id);
                }
            }
            Op::Resolve {
                bond_ix,
                drift_bps,
            } => {
                if bond_ids.is_empty() {
                    continue;
                }
                let id = bond_ids[*bond_ix as usize % bond_ids.len()];
                let _ = led.resolve(id, "bob", *drift_bps, &cfg);
            }
        }
    }
    let states: Vec<BondState> = led.iter().map(|(_, b)| b.state).collect();
    (led.metrics().snapshot(), states)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 32, ..ProptestConfig::default() })]

    /// Replay-determinism: running the same op sequence on two independent
    /// ledgers produces byte-identical metric snapshots + bond states. This is
    /// the invariant that Drift #F's HMAC chain depends on — any non-determinism
    /// here breaks replayability downstream.
    #[test]
    fn replay_determinism_metrics_and_states(ops in prop::collection::vec(op_strategy(), 1..24)) {
        let (snap_a, states_a) = run_sequence(&ops);
        let (snap_b, states_b) = run_sequence(&ops);
        prop_assert_eq!(snap_a, snap_b);
        prop_assert_eq!(states_a, states_b);
    }
}
