# Sprint 284 — NativeProcess shell injection fix

**Date:** 2026-12-13  **Closes:** G173

`urace-executor/src/native_fallback.rs` — Replace `Command::new("sh").arg("-c").arg(&task.command)` with `Command::new(&argv[0]).args(&argv[1..])` where `argv` is split from a new `NativeTask.argv: Vec<String>` field. The old `command: String` field is kept as a deprecated fallback that strips shell metacharacters (`|`, `;`, `&`, `` ` ``, `$`, `(`, `)`, `<`, `>`, `\`) before constructing a single-element argv. `NativeTask` gains `argv` as the preferred constructor path. Test: `injection_attempt_does_not_execute_shell_metacharacters` — command with `; rm -rf /tmp/probe` does not execute the second command.
