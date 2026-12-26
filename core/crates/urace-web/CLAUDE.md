# urace-web

## Role
Axum + MiniJinja + HTMX dashboard: public reserve endpoints, governance / portfolio / vitals pages, metrics, and state-reader views.

## Entry points
- src/lib.rs — app router assembly
- src/auth.rs — authentication layer (dashboard side, not reserve side)
- src/state_reader.rs — read-only state projection
- src/observability.rs — tracing + metrics middleware
- src/routes/reserve.rs — public `/reserve` + `/reserve.json` + proof-of-reserves
- src/routes/{portfolio, products, exchange, economics, settlement, goals}.rs — dashboard views

## Local commands
cd core && cargo build -p urace-web -j1
cd core && cargo test --lib -p urace-web -j1

## Owned invariants
- Reserve transparency invariant: `/reserve`, `/reserve.json`, and `/proof-of-reserves/*` are public, unauthenticated, uncached, and serve atomic daily reports.

## Pitfalls
- Never gate `/reserve*` or `/proof-of-reserves/*` behind auth or caching middleware.
- MiniJinja templates expect specific context keys from `state_reader.rs`; keep field names stable.
- HTMX fragments and full pages share handlers — check return type before "simplifying".
