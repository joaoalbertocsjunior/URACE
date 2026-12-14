# Sprint 243 — OpenTelemetry spans on P2P and settlement paths

**Date:** 2026-12-13  **Closes:** G189  **Status:** Done

Spans added to `p2p_dispatch.rs`: `urace.p2p.gossip_lookup`, `urace.p2p.dht_lookup`, `urace.p2p.bid_request`, `urace.p2p.remote_cache_hit`; spans added to `settlement_manager.rs`: `urace.settlement.attempt` and `urace.settlement.rail` with rail name and tx_hash attributes; test `otel_spans` extended to assert P2P and settlement spans recorded in one-cycle run with mock.
