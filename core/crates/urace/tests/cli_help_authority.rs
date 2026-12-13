//! Sprint 188 — CLI help §62z authority annotation tests.

use clap::CommandFactory;
use urace::cli::Cli;

#[test]
fn cli_help_shows_authority_scope() {
    let cmd = Cli::command();
    let propose = cmd
        .find_subcommand("propose")
        .expect("propose subcommand must exist");

    let help = propose.clone().render_long_help().to_string();

    assert!(
        help.contains("authority-gated"),
        "propose --help must contain 'authority-gated', got:\n{help}"
    );
}

#[test]
fn settle_help_shows_authority_scope() {
    let cmd = Cli::command();
    let settle = cmd
        .find_subcommand("settle")
        .expect("settle subcommand must exist");

    let help = settle.clone().render_long_help().to_string();

    assert!(
        help.contains("authority-gated"),
        "settle --help must contain 'authority-gated', got:\n{help}"
    );
}
