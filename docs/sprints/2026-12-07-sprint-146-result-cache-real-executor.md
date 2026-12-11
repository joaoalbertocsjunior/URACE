# Sprint 146 — Result cache validation with real executor

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

Verify that identical prompts are served from cache after first execution, that cache hits complete in < 10ms, and that LRU eviction and TTL expiration work correctly.

## Background

`ResultCache` (urace-executor/src/result_cache.rs): SHA-256 keyed, 100-entry LRU, configurable TTL (default 3600s), optional JSONL persistence. First execution: `cache.get(hash)` → None → executor called → result stored. Second execution (same prompt): `cache.get(hash)` → Some → executor not called, < 10ms.

## Changes required

### `urace/tests/executor_result_cache.rs` (new file)

Test `result_cache_avoids_duplicate_execution` (no env required):
1. Build `ResultCache::new(100, 3600)`.
2. Assert `cache.get(&hash_1).is_none()` (miss).
3. `cache.put(&hash_1, result, 0.001)`.
4. Assert `cache.get(&hash_1).is_some()` (hit).
5. Assert `cache.get(&hash_2).is_none()` for different prompt hash.

Test `openhands_real_cache_hit_avoids_executor_call` (skips if env vars absent):
1. Run `ctx.run_one_cycle()` with goal — record `elapsed_1`.
2. Run same goal again — record `elapsed_2`.
3. Assert `elapsed_2 < elapsed_1 / 2 || elapsed_2.as_millis() < 10`.

Also test LRU eviction (insert 101 entries, assert first entry evicted) and TTL expiration (insert with TTL 1s, sleep 2s, assert `get()` returns `None`).

## Acceptance criteria

```sh
cargo test -p urace --test executor_result_cache -- result_cache_avoids_duplicate_execution
# with real executor:
OPENHANDS_URL=http://localhost:3000 ANTHROPIC_API_KEY=sk-ant-... \
    cargo test -p urace --test executor_result_cache -- --ignored openhands_real_cache_hit_avoids_executor_call
```

Cache hit < 10ms. LRU eviction works at capacity. TTL expiration returns `None`.

## What this closes

Result cache hit performance (< 10ms) and TTL eviction have never been validated against real executor output. Without this test, a regression in the cache key computation or TTL check would not surface in CI, and operators would silently pay for duplicate LLM calls.

## Dependencies

Sprint 145 (Real executor test script). `ResultCache` must be publicly importable from `urace-executor`.
