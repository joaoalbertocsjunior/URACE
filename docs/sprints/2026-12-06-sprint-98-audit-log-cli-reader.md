# Sprint 98 — Audit log CLI reader: `urace audit tail`

**Date:** 2026-12-06
**Status:** Planned

## Goal

`urace audit tail [--last N]` reads the last N entries from `state/audit.jsonl` and prints them in a human-readable format. `urace audit filter --kind MintTriggered` filters by `AuditKind`. Both commands work without a running daemon.

## Background

`AuditLedger` in `core/crates/urace-audit/src/lib.rs` is backed by a JSONL journal. `AuditEvent` has fields `kind: AuditKind`, `actor: String`, `payload: serde_json::Value`, `at: String`.

`AuditKind` variants (from Sprint 53) include `MintTriggered`, `GoalCreated`, `WorkBid`, `WorkFailed`, `SettlementDenied`, `AuthorityDenied`, `P2PPeerCredited`, etc.

`urace audit` as a subcommand does not exist. The existing evidence/blocker/decision commands handle governance objects, not raw audit log access.

The audit journal uses HMAC-chained append. The `verify_integrity()` method re-reads and re-verifies all HMACs before returning entries. This is safe for read-only CLI use.

## Gap

1. No `urace audit` subcommand.
2. No human-readable format for audit entries.
3. No filter-by-kind capability from the CLI.
4. `verify_integrity()` is called but its result is not surfaced to the operator in a friendly way.

## Changes required

### `core/crates/urace/src/cli.rs`

Add `Commands::Audit { cmd: AuditCommands }`.

```rust
pub enum AuditCommands {
    Tail { last: Option<usize> },
    Filter { kind: String },
    Verify,
}
```

### `core/crates/urace/src/main.rs`

Add `handle_audit(root, cmd, json)`:

**Tail**: opens `state/audit.jsonl` as plain JSONL (not via `AuditLedger::open` which requires HMAC key — use the derive helper). Reads last N lines (default 20). Pretty-prints: `[2026-12-06T14:32:01Z] MintTriggered (daemon) → goal_id=g1 amount=100`.

**Filter**: reads all entries, filters by `kind` field string match (e.g. `--kind MintTriggered`).

**Verify**: calls `AuditLedger::open(...).verify_integrity()` and prints `OK` or lists bad entries.

For security: `handle_audit` reads the HMAC key the same way `LoopContext::new` does via `derive_journal_key(root)`.

### `core/crates/urace-audit/src/lib.rs`

Verify `verify_integrity()` returns `Vec<JournalEntry>` or `Result<Vec<_>, JournalError>`. Confirm the entry format has accessible `kind`, `actor`, `payload`, `at` fields.

## Acceptance criteria

```sh
urace audit tail --last 5
# → last 5 audit entries in human-readable format

urace audit filter --kind MintTriggered
# → only MintTriggered entries

urace audit verify
# → "Audit log integrity: OK (N entries)" or "TAMPERED: entry at seq=X"

cargo test -p urace -- audit_cli_tail
cargo test  # workspace green
```

## Dependencies

Sprint 53 (RuntimeEvent expansion), Sprint 65 (UCR balance CLI)
