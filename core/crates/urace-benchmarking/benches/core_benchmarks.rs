// Core performance benchmarks for urace-authority and urace-ledger (Item 24-D).
//
// Run as smoke test in CI with:
//   cargo bench -p urace-benchmarking -- --test
// (--test runs each benchmark once to verify it compiles and executes)
//
// For baseline measurements run without --test.

use criterion::{criterion_group, criterion_main, Criterion};
use urace_authority::{AuthorityConfig, Autonomy, BudgetWindow, Objective, resolve_with_config};
use urace_ledger::pack;

fn make_obj(scope: &str, title: &str) -> Objective {
    Objective {
        id: None,
        scope: scope.to_owned(),
        title: title.to_owned(),
        reason: None,
        necessity_evidence: None,
        lower_impact_route_sufficient: None,
        subset_ref: None,
    }
}

fn bench_authority_resolve(c: &mut Criterion) {
    let cfg = AuthorityConfig {
        autonomy: Autonomy::Full,
        delegated: vec!["local implementation changes".to_owned()],
        reserved: vec![],
        ..Default::default()
    };
    let bw = BudgetWindow::unlimited();
    let obj = make_obj("implementation", "add feature benchmark");

    c.bench_function("authority_resolve_allowed", |b| {
        b.iter(|| {
            let _ = resolve_with_config(
                &obj,
                &cfg,
                None,
                &[],
                &bw,
            );
        })
    });

    let denied_obj = make_obj("implementation", "bypass authority check");
    c.bench_function("authority_resolve_denied_reserved_phrase", |b| {
        b.iter(|| {
            let _ = resolve_with_config(
                &denied_obj,
                &cfg,
                None,
                &[],
                &bw,
            );
        })
    });
}

fn bench_ledger_pack(c: &mut Criterion) {
    // Benchmark pack/unpack for a small and a medium payload.
    let small_payload = b"{ \"schema\": \"urace-signed-block-v1\", \"sequence\": 1 }";
    let medium_payload = vec![b'x'; 4096];

    c.bench_function("ledger_pack_small", |b| {
        b.iter(|| {
            let _ = pack(small_payload);
        })
    });

    c.bench_function("ledger_pack_4k", |b| {
        b.iter(|| {
            let _ = pack(&medium_payload);
        })
    });
}

criterion_group!(benches, bench_authority_resolve, bench_ledger_pack);
criterion_main!(benches);
