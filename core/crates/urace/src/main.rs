//! URACE — governance-first P2P runtime.
//!
//! CLI entry point.  All logic lives in the `urace` library crate (`lib.rs`).
//! This file is a thin wrapper so the binary remains named `urace` without
//! pulling in a second copy of the runtime.

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    urace::run().await
}
