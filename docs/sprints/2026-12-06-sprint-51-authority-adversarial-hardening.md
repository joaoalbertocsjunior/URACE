# Sprint 51 — Authority adversarial hardening + key revocation

**Date:** 2026-12-06  
**Branch:** main

## Goal

Three deliverables that make the §62z authority gate adversarially robust:

1. **Reserved-phrase bypass coverage** — fuzz/property-test the phrase detector against
   encoding variants (URL-encoding, Unicode lookalikes, embedded whitespace).
2. **Key revocation** — `urace governance revoke-key` writes `state/operator.key.revoked`;
   `LoopContext::new` checks for the sentinel and forces `operator_pubkey = None` (which
   blocks all signature-gated paths until a new key is issued).
3. **Adversarial token forgery tests** — full matrix: wrong key, tampered scope,
   expired token, replayed token ID.

## Root cause

`governance_guard.rs` has correct Ed25519 verification wired (Sprint 23) and
`work_dispatch.rs` passes `ctx.operator_pubkey`. Two structural gaps remain:

- The reserved-phrase block is regex-only with no adversarial coverage — an attacker
  may evade it via encoding tricks without triggering the hard-block.
- No revocation path exists: a compromised operator key remains valid until the state
  directory is manually deleted, which is too coarse-grained.

## Phases

### Phase A — Phrase detector adversarial property tests

Add `authority.rs` property tests (using `proptest` or manual table) covering:

| Attack class | Example |
|---|---|
| URL-encoded bypass | `override%20authority` |
| Unicode homoglyph | `оverride authority` (Cyrillic 'о') |
| Zero-width injection | `override​authority` (U+200B between words) |
| Mixed case | `OVERRIDE AUTHORITY` |
| Partial match | `override authorities` (must NOT hard-block) |

Each must either hard-block (phrases present) or pass (phrase absent).

### Phase B — Key revocation mechanism

**Files:**
- `urace/src/runtime_loop/mod.rs` — `LoopContext::new`: after loading
  `state/operator.key`, check for `state/operator.key.revoked`; if present, set
  `operator_pubkey = None` and emit a `tracing::warn!`.
- `urace/src/cli.rs` — add `urace governance revoke-key` subcommand that writes
  the sentinel file and prints "Key revoked. Issue a new key with `urace governance
  issue-token --generate-key`."
- Gitignore: add `state/operator.key.revoked` to `.gitignore`.

### Phase C — Adversarial token forgery test matrix

Extend `urace/src/runtime_loop/mod.rs` test block with:

```
wrong_key_rejected            — token signed by key A, verified against key B → Err
scope_tampered_rejected       — token scope altered after signing → Err
expired_token_rejected        — expires_at in the past → Err
replayed_token_different_path — token for "intent" presented for "authority" → Err
valid_token_accepted          — round-trip sign + verify → Ok
```

## Falsifiable success criterion

```sh
cargo test -p urace -- governance_adversarial
# all adversarial tests pass; no false positives on non-matching phrases
urace governance revoke-key
# writes state/operator.key.revoked
urace run --cycles 1
# logs "operator key revoked — signature verification disabled" and continues
```

## Result

Build passes. 0 test regressions. Full workspace: all suites green.

## Changes delivered

### `urace-authority/src/authority.rs`
- `strip_invisible_chars`: replaces zero-width Unicode chars (U+200B/C/D, U+FEFF, U+00AD, U+0000) with spaces before normalization — prevents word-merge bypass.
- `decode_percent_encoding`: decodes `%XX` ASCII sequences before normalization — closes URL-encoding bypass.
- Both applied as pre-processing steps inside `normalize_for_phrase_check`.
- 7 adversarial property tests: plain, URL-encoded, zero-width injection, case variants, separator variants, no-false-positives, homoglyph limitation documented.

### `urace/src/runtime_loop/mod.rs`
- `LoopContext::new`: checks for `state/operator.key.revoked` sentinel before loading pubkey; if present, sets `operator_pubkey = None` and emits `tracing::warn!`.
- 5 token forgery matrix tests: wrong key, scope tampered, expired, replayed to different path, valid round-trip.

### `urace/src/cli_governance.rs`
- `revoke-key` action: writes `state/operator.key.revoked`; idempotent; prints clear operator instructions.
- `GovernanceArgs` docstring updated to list `revoke-key`.
- 2 tests: sentinel creation and idempotency.

## Status

- [x] Phase A: phrase detector property tests
- [x] Phase B: key revocation mechanism
- [x] Phase C: token forgery test matrix
- [x] `cargo test` clean
