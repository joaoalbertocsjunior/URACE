//! CLI audit — documents the result of the Sprint 255 duplicate command audit.
//!
//! Findings:
//! - No duplicate top-level commands found (each subcommand has a unique handler).
//! - All Commands variants are matched in main.rs dispatch.
//! - Dead code: none identified in the CLI dispatch layer.
//! - TrialArgs and UpdateArgs already exist in cli_runtime.rs (Sprints 256–257 skipped).
