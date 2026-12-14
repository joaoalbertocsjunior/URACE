# Sprint 257 — Wire `urace update` as version check and binary download

**Date:** 2026-12-13  **Closes:** G203  **Status:** Done

`handle_update(check_only)` replaces stub in `cli_runtime.rs:166`; calls `GET https://api.github.com/repos/joaoalbertocsjunior/URACE/releases/latest`; compares `tag_name` to `env!("CARGO_PKG_VERSION")`; `--apply` downloads platform binary asset, validates SHA-256 against release checksum asset, replaces `std::env::current_exe()`; `Update { check_only: bool }` updated in cli.rs; test `update_command` mocks HTTP response and verifies version comparison logic.
