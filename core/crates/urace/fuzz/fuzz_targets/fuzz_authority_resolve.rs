// Fuzz target: authority resolution must never panic on arbitrary UTF-8 input.
//
// Run with: cargo fuzz run fuzz_authority_resolve
// (requires `cargo install cargo-fuzz` and a nightly toolchain)
// This file is NOT compiled by `cargo test --workspace`.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(s) = std::str::from_utf8(data) {
        // Split on NUL into title / scope / reason (up to 3 parts).
        let parts: Vec<&str> = s.splitn(3, '\x00').collect();
        let title = *parts.first().unwrap_or(&"");
        let scope = *parts.get(1).unwrap_or(&"");
        let reason = parts.get(2).copied();

        let objective = urace_authority::Objective {
            id: None,
            scope: scope.to_owned(),
            title: title.to_owned(),
            reason: reason.map(str::to_owned),
            necessity_evidence: None,
            lower_impact_route_sufficient: None,
            subset_ref: None,
        };

        let config = urace_authority::AuthorityConfig::default();
        let budget = urace_authority::BudgetWindow::unlimited();

        // Must not panic for any input.
        let _result = urace_authority::resolve_with_config(
            &objective,
            &config,
            None,
            &[],
            &budget,
        );
    }
});
