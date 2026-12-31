# urace-types

## Role
Core shared data types: SignedRecord, PeerInfo, SourceRecord, AuthorityOutcome, LedgerEntry, primitives, work-market types, executor contract, net boundary types, language detector.

## Entry points
- src/lib.rs — re-exports.
- src/primitives.rs — fundamental IDs and scalars.
- src/authority.rs — AuthorityOutcome shape (data only).
- src/ledger.rs — LedgerEntry record type.
- src/peer.rs, src/source.rs, src/work.rs — peer, source-of-truth, work-market records.
- src/executor_contract.rs — Executor trait boundary types.
- src/net/ — on-wire boundary types.
- src/language_detector.rs, src/stopwords.rs — whatlang + stop-words helpers.

## Local commands
cd core && cargo build -p urace-types -j1
cd core && cargo test --lib -p urace-types -j1

## Pitfalls
- Leaf crate with only urace-crypto as internal dep; do not add heavy deps here — many crates sit downstream.
- Types are serde-stable wire shapes; renaming fields breaks ledger replay and peer compatibility.
- No business logic here — enforcement lives in urace-authority, urace-ledger, urace-economics.
- `tests/wire_schema_tests.rs` is the Rule-B + version-discipline lint for `docs/spec/wire/*.proto`. Adding a denylisted field name (`private_key`, `secret_key`, `signing_key`, `nonce`, `seed`, `share`, `hmac_key`, …) or a top-level message without a `version` field breaks `cargo test -p urace-types`. Fix the schema, never the lint.
