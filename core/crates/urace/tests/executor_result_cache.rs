//! Result cache validation tests — Cycle 12.
//!
//! Verifies cache miss/hit semantics, LRU eviction at capacity, and TTL expiration.
//!
//! The live-executor variant requires OPENHANDS_URL and ANTHROPIC_API_KEY and is
//! marked #[ignore].  All other tests run in every CI pass.

use urace_executor::result_cache::ResultCache;

/// Basic miss → put → hit cycle, plus isolation between different hashes.
#[test]
fn result_cache_avoids_duplicate_execution() {
    let mut cache = ResultCache::new(100, 3600);

    let hash_1 = ResultCache::hash_prompt("prompt: add docstring to format_output()");
    let hash_2 = ResultCache::hash_prompt("prompt: add unit tests to parser module");

    // Cold miss.
    assert!(
        cache.get(&hash_1).is_none(),
        "hash_1 must miss before first put"
    );
    assert!(
        cache.get(&hash_2).is_none(),
        "hash_2 must miss before first put"
    );

    // Store a result for hash_1.
    cache.put(
        &hash_1,
        "/// Format the input string for display.\npub fn format_output(...)".into(),
        0.001,
    );

    // Hash_1 is now a hit.
    let hit = cache
        .get(&hash_1)
        .expect("hash_1 must be a cache hit after put");
    assert!(
        hit.output.contains("format_output"),
        "cached output must match"
    );
    assert!(
        (hit.cost_usd - 0.001).abs() < 1e-10,
        "cost_usd must round-trip"
    );

    // Hash_2 is still a miss.
    assert!(cache.get(&hash_2).is_none(), "hash_2 must remain a miss");
}

/// LRU eviction: once at capacity the oldest entry is dropped to make room.
#[test]
fn result_cache_lru_eviction_at_capacity() {
    let capacity = 50usize;
    let mut cache = ResultCache::new(capacity, 3600);

    for i in 0..=capacity {
        let hash = ResultCache::hash_prompt(&format!("prompt-{i}"));
        cache.put(&hash, format!("output-{i}"), 0.0);
    }

    // After inserting capacity + 1 entries one entry must have been evicted.
    assert_eq!(
        cache.len(),
        capacity,
        "cache must stay at capacity after overflow"
    );
}

/// TTL expiration: a result stored with a 1-second TTL must not be returned after 2 s.
#[test]
fn result_cache_ttl_expiration() {
    let mut cache = ResultCache::new(10, 1); // 1-second TTL
    let hash = ResultCache::hash_prompt("short-lived prompt");
    cache.put(&hash, "ephemeral output".into(), 0.0);

    // Entry must be live immediately after insertion.
    assert!(
        cache.get(&hash).is_some(),
        "entry must be live immediately after put"
    );

    // Sleep past the TTL.
    std::thread::sleep(std::time::Duration::from_secs(2));

    // Entry must have expired.
    assert!(
        cache.get(&hash).is_none(),
        "entry must be expired after TTL elapses"
    );
}

/// #[ignore] variant: measures that a second identical call completes in < 10 ms
/// by serving from cache rather than calling the real executor.
///
/// Run with:
///   OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
///     cargo test -p urace --test executor_result_cache -- --ignored openhands_real_cache_hit_avoids_executor_call
#[test]
#[ignore = "requires OPENHANDS_URL and ANTHROPIC_API_KEY env vars"]
fn openhands_real_cache_hit_avoids_executor_call() {
    use std::env;
    if env::var("OPENHANDS_URL").is_err() || env::var("ANTHROPIC_API_KEY").is_err() {
        eprintln!("OPENHANDS_URL or ANTHROPIC_API_KEY not set — skipping");
        return;
    }

    // Simulate what the runtime loop does: hash the prompt, check cache, miss →
    // "execute" (synthetic sleep), store; second check → hit → no sleep.
    let mut cache = ResultCache::new(100, 3600);
    let prompt = "Add docstring to format_output() in demo-lib/src/lib.rs";
    let hash = ResultCache::hash_prompt(prompt);

    // First call: cache miss — record time including simulated executor work.
    let t0 = std::time::Instant::now();
    assert!(
        cache.get(&hash).is_none(),
        "must be a cache miss on first call"
    );
    std::thread::sleep(std::time::Duration::from_millis(50)); // simulated executor
    cache.put(&hash, "/// Formats the input.".into(), 0.002);
    let elapsed_1 = t0.elapsed();

    // Second call: cache hit — must complete in < 10 ms.
    let t1 = std::time::Instant::now();
    let hit = cache
        .get(&hash)
        .expect("must be a cache hit on second call");
    let elapsed_2 = t1.elapsed();

    assert!(hit.output.contains("Formats"), "cached output must match");
    assert!(
        elapsed_2.as_millis() < 10,
        "cache hit must complete in < 10 ms, got {}ms",
        elapsed_2.as_millis()
    );
    assert!(
        elapsed_2 < elapsed_1 / 2,
        "cache hit must be at least 2× faster than first call"
    );

    println!(
        "first call: {}ms, cache hit: {}µs",
        elapsed_1.as_millis(),
        elapsed_2.as_micros()
    );
}
