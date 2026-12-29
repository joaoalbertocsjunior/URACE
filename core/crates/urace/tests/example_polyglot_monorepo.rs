//! R2 — Integration test: polyglot_monorepo example files are well-formed.

#[test]
fn polyglot_monorepo_example_has_required_files() {
    let example_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/polyglot_monorepo");

    assert!(
        example_root.exists(),
        "polyglot_monorepo example must exist: {:?}",
        example_root
    );
    assert!(
        example_root.join("urace.toml").exists(),
        "urace.toml required"
    );
    assert!(
        example_root.join("services/api/src/lib.rs").exists(),
        "Rust API component required"
    );
    assert!(
        example_root.join("ml/pipeline/pipeline.py").exists(),
        "Python pipeline required"
    );
    assert!(
        example_root.join("frontend/src/ErrorBoundary.tsx").exists(),
        "TypeScript frontend required"
    );
}

#[test]
fn polyglot_monorepo_has_three_specs() {
    let specs_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/polyglot_monorepo/.urace/specs");

    assert!(specs_dir.exists(), "specs dir required: {:?}", specs_dir);
    let count = std::fs::read_dir(&specs_dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .ok()
                .map(|e| e.path().extension().map(|x| x == "spec").unwrap_or(false))
                .unwrap_or(false)
        })
        .count();
    assert_eq!(count, 3, "must have 3 specs, found {}", count);
}

#[test]
fn rust_component_has_lru_cache_tests() {
    let lib_rs = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/polyglot_monorepo/services/api/src/lib.rs");

    let content = std::fs::read_to_string(&lib_rs).unwrap();
    assert!(
        content.contains("cache_stores_and_retrieves"),
        "must have cache test"
    );
    assert!(
        content.contains("cache_evicts_on_capacity"),
        "must have eviction test"
    );
}
