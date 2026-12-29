use urace::chain_units_audit::chain_units_single_source;
use urace::config::{validate_config_coherence, RuntimeConfig};
use urace::timestamp::{now_unix_ms, now_unix_secs};
use urace::tunnel_audit::tunnel_manager_absent;

#[test]
fn tunnel_manager_absent_returns_true() {
    assert!(tunnel_manager_absent());
}

#[test]
fn chain_units_single_source_returns_true() {
    assert!(chain_units_single_source());
}

#[test]
fn validate_config_coherence_zero_threshold_warns() {
    let mut cfg = RuntimeConfig::default();
    cfg.attestation_threshold = 0;
    let warnings = validate_config_coherence(&cfg);
    assert!(
        !warnings.is_empty(),
        "zero attestation_threshold must produce a warning"
    );
    assert!(warnings[0].contains("attestation_threshold is 0"));
}

#[test]
fn validate_config_coherence_nonzero_threshold_clean() {
    let cfg = RuntimeConfig::default(); // default is 2
    let warnings = validate_config_coherence(&cfg);
    assert!(
        warnings.is_empty(),
        "default config should produce no coherence warnings"
    );
}

#[test]
fn now_unix_secs_increases_monotonically() {
    let t1 = now_unix_secs();
    let t2 = now_unix_secs();
    assert!(t2 >= t1, "timestamps must be non-decreasing");
}

#[test]
fn now_unix_ms_gt_zero() {
    let ms = now_unix_ms();
    assert!(ms > 0, "Unix ms timestamp must be positive");
}
