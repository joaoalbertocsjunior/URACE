/// Circuit breaker logic tests — mirrors the constants in work_dispatch.rs.
/// Can't import from the binary crate directly, so logic is replicated here.
use std::collections::HashMap;
use std::time::{Duration, Instant};

const FAILURE_THRESHOLD: u32 = 3;
const RESET_SECS: u64 = 60;

fn is_circuit_open(breakers: &mut HashMap<String, (u32, Instant)>, peer_id: &str) -> bool {
    if let Some(entry) = breakers.get_mut(peer_id) {
        if entry.0 >= FAILURE_THRESHOLD {
            if entry.1.elapsed().as_secs() >= RESET_SECS {
                entry.0 = 0;
                return false;
            }
            return true;
        }
    }
    false
}

fn record_failure(breakers: &mut HashMap<String, (u32, Instant)>, peer_id: &str) -> bool {
    let entry = breakers
        .entry(peer_id.to_string())
        .or_insert((0, Instant::now()));
    entry.0 += 1;
    entry.1 = Instant::now();
    entry.0 >= FAILURE_THRESHOLD
}

#[test]
fn peer_circuit_breaker_opens_on_failures() {
    let mut breakers: HashMap<String, (u32, Instant)> = HashMap::new();
    let peer = "peer-A";

    assert!(
        !is_circuit_open(&mut breakers, peer),
        "circuit should be closed initially"
    );

    let opened1 = record_failure(&mut breakers, peer);
    assert!(!opened1, "circuit should not open after 1 failure");
    assert!(!is_circuit_open(&mut breakers, peer));

    let opened2 = record_failure(&mut breakers, peer);
    assert!(!opened2, "circuit should not open after 2 failures");
    assert!(!is_circuit_open(&mut breakers, peer));

    let opened3 = record_failure(&mut breakers, peer);
    assert!(opened3, "circuit should open after 3rd failure");
    assert!(
        is_circuit_open(&mut breakers, peer),
        "circuit should be open"
    );
}

#[test]
fn peer_circuit_breaker_resets_after_timeout() {
    let mut breakers: HashMap<String, (u32, Instant)> = HashMap::new();
    let peer = "peer-B";

    for _ in 0..3 {
        record_failure(&mut breakers, peer);
    }
    assert!(
        is_circuit_open(&mut breakers, peer),
        "circuit should be open after 3 failures"
    );

    // Simulate elapsed time by backdating the timestamp.
    if let Some(entry) = breakers.get_mut(peer) {
        entry.1 = Instant::now() - Duration::from_secs(RESET_SECS + 1);
    }

    assert!(
        !is_circuit_open(&mut breakers, peer),
        "circuit should reset after timeout"
    );
    // Counter should be cleared.
    assert!(
        !is_circuit_open(&mut breakers, peer),
        "circuit should remain closed after reset"
    );
}
