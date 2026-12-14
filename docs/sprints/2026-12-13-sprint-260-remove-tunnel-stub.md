# Sprint 260 — Remove urace-net TunnelManager dead code

**Date:** 2026-12-13  **Closes:** G206  **Status:** Done

`urace-net/src/tunnel.rs` deleted — `TunnelManager` was completely unreferenced from the runtime (no instantiation anywhere in `urace/src/`); `pub mod tunnel` removed from `urace-net/src/lib.rs`; `urace-net` dependency removed from `urace/Cargo.toml` if no other exports remain; `cargo build` and `cargo clippy` green with no dead_code warnings for this stub.
