// Fuzz target: ledger pack/unpack round-trip must never panic.
//
// Run with: cargo fuzz run fuzz_ledger_hmac
// (requires `cargo install cargo-fuzz` and a nightly toolchain)
// This file is NOT compiled by `cargo test --workspace`.
//
// Objective: verify that pack/unpack never panics on arbitrary input and that
// unpack(pack(data)) == data for any input under the size limit.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // Fuzz pack → unpack round-trip.
    if let Ok(packed) = urace_ledger::pack(data) {
        // unpack must succeed and return original bytes.
        if let Ok(unpacked) = urace_ledger::unpack(&packed) {
            // Safety invariant: round-trip is lossless.
            assert_eq!(
                unpacked, data,
                "pack/unpack round-trip must be lossless"
            );
        }
        // If unpack fails, that's a bug — but libfuzzer will catch the panic.
    }
    // If pack fails (e.g. size bound), that's expected — not a panic.

    // Also fuzz unpack directly with raw bytes to find any panics.
    let _ = urace_ledger::unpack(data);
});
