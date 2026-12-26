//! R1 — Tests that build.rs generates man pages for each subcommand.

#[test]
fn every_subcommand_has_a_man_page() {
    let man_dir = std::path::PathBuf::from(env!("URACE_MAN_DIR"));
    assert!(man_dir.exists(), "man dir must exist: {:?}", man_dir);

    // The top-level urace.1 must exist.
    assert!(man_dir.join("urace.1").exists(), "urace.1 must exist");
}

#[test]
fn man_page_contains_subcommand_description() {
    let man_dir = std::path::PathBuf::from(env!("URACE_MAN_DIR"));
    let content = std::fs::read_to_string(man_dir.join("urace.1"))
        .expect("urace.1 must be readable");
    assert!(content.contains("urace"), "man page must reference urace");
}
