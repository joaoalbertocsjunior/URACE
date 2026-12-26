# urace-product

## Role
Product catalog, product-improvement loop, portfolio management, git-metric sampling, Claude task generation, metrics dashboard, product similarity and watchdog.

## Entry points
- src/lib.rs — module surface
- src/product.rs, src/product_profile.rs, src/product_store.rs — product model + storage
- src/product_creation.rs, src/product_similarity.rs — creation + dedup
- src/portfolio.rs, src/portfolio_runner.rs — portfolio orchestration
- src/improvement_loop.rs — autonomous improvement driver
- src/claude_task_generator.rs — Claude-driven task synthesis
- src/git_metric_sampler.rs, src/metrics_dashboard.rs, src/watchdog.rs

## Local commands
cd core && cargo build -p urace-product -j1
cd core && cargo test --lib -p urace-product -j1

## Owned invariants
None owned at root-CLAUDE.md invariant level.

## Pitfalls
- `improvement_loop.rs` dispatches work through `urace-work` / `urace-executor` — do not call executors directly from this crate.
- Product similarity feeds `product_creation.rs` dedup; threshold changes affect catalog growth — gate behind config, not hardcoded.
- `watchdog.rs` kills stuck improvement runs; new long-running tasks must register with it.
