/// Sprint 87 — STUN probe live test (requires internet).
/// Only runs with --features live_stun_test to keep CI fast.

#[cfg(feature = "live_stun_test")]
#[test]
fn stun_probe_returns_addr() {
    let addr = urace_net::probe_external_addr("stun.l.google.com:19302")
        .expect("STUN probe should return an address");
    assert!(addr.port() > 0, "external port must be non-zero");
}
