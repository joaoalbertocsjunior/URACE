//! M3 — Snapshot tests for CLI help text.

#[test]
fn cli_help_text_snapshot() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_urace"))
        .arg("--help")
        .output()
        .expect("failed to run urace --help");
    insta::assert_snapshot!(String::from_utf8_lossy(&output.stdout).as_ref());
}

#[test]
fn improve_subcommand_help_snapshot() {
    let output = std::process::Command::new(env!("CARGO_BIN_EXE_urace"))
        .args(["improve", "--help"])
        .output()
        .expect("failed to run urace improve --help");
    insta::assert_snapshot!(String::from_utf8_lossy(&output.stdout).as_ref());
}
