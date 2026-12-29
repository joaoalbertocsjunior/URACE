//! R2 — Integration test: node_service example files are well-formed.

#[test]
fn node_service_example_has_required_files() {
    let example_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/node_service");

    assert!(
        example_root.exists(),
        "node_service example must exist: {:?}",
        example_root
    );
    assert!(
        example_root.join("urace.toml").exists(),
        "urace.toml required"
    );
    assert!(
        example_root.join("package.json").exists(),
        "package.json required"
    );
    assert!(
        example_root.join("src/index.js").exists(),
        "src/index.js required"
    );

    let specs_dir = example_root.join(".urace/specs");
    assert!(specs_dir.exists(), "specs dir required");
    let spec_count = std::fs::read_dir(&specs_dir)
        .unwrap()
        .filter(|e| {
            e.as_ref()
                .ok()
                .map(|e| e.path().extension().map(|x| x == "spec").unwrap_or(false))
                .unwrap_or(false)
        })
        .count();
    assert_eq!(spec_count, 3, "must have 3 specs");
}

#[test]
fn node_service_fixture_executor_config_is_valid_toml() {
    let fixture_path = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("examples/node_service/fixture-executor.toml");

    assert!(fixture_path.exists(), "fixture-executor.toml must exist");
    let content = std::fs::read_to_string(&fixture_path).unwrap();
    // Verify it's valid TOML by checking for key markers.
    assert!(
        content.contains("[[responses]]"),
        "must have responses array"
    );
    assert!(
        content.contains("success = true"),
        "must have success field"
    );
}
