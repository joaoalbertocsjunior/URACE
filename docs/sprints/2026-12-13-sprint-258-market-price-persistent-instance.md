# Sprint 258 — Fix `urace market price` to use persistent bid history

**Date:** 2026-12-13  **Closes:** G204  **Status:** Done

`WorkMarket::load_from_bids_file(path)` added to `urace-work/src/work_market.rs` — replays `BidReceived` events from `state/work_bids.jsonl` into rolling bid window; `handle_market_price()` in `cli_work.rs` calls `load_from_bids_file` instead of `WorkMarket::new()`; prints informative error and exits non-zero when bid history absent; test `market_price_persistent` writes 5 known bids to state file and verifies non-zero median price returned.
