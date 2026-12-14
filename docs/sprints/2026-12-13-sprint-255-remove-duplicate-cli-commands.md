# Sprint 255 — Remove duplicate top-level CLI commands

**Date:** 2026-12-13  **Closes:** G201  **Status:** Done

`Commands::Balance` (main.rs:210) and `Commands::Withdraw` (main.rs:214) removed — both duplicated `urace token balance` and `urace token withdraw`; `Price` subcommand removed from `WorkCommands` — duplicated `urace market price`; existing test suite updated; test `cli_no_duplicates` verifies duplicate command paths absent from --help output.
