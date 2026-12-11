# Sprint 159 — External API and MCP bridge documentation

**Date:** 2026-12-07
**Status:** 🔲 Planned

## Goal

`docs/api/` gains three files: `MCP_TOOLS.md` (per-tool §62z scope, input/output schema, example call), `CLI_REFERENCE.md` (all subcommands with examples), and `INTEGRATION_GUIDE.md` (how to wire an external agent via MCP bridge). `urace-mcp/src/tools.rs` gets rustdoc comments on all tool functions. `cargo doc --no-deps -p urace-mcp` produces zero warnings.

## Background

`urace-mcp/src/tools.rs` maps each MCP tool to its §62z authority scope via `authority_scope_for_tool()` (closed in Sprint G-11). The per-tool scope mapping exists in code but is not documented for external integrators. An operator wiring a Claude app to URACE via the MCP bridge currently has no reference for which tools require which delegations.

`urace-authority/src/authority.rs` (1,702 lines) is the authority surface. External agents must understand the scope/delegation model before attempting to call financial tools.

## Changes required

### `core/crates/urace-mcp/src/tools.rs`

Add `///` rustdoc to each tool function: purpose, §62z scope, required delegation. This is the source of truth `MCP_TOOLS.md` is generated from (manual first pass acceptable).

### `docs/api/MCP_TOOLS.md` (new)

Table per tool: `tool_name | scope | required_delegation | input_schema | output_schema | example`.
Source: `is_qualifying_mcp_tool()` and `authority_scope_for_tool()` from `tools.rs`.

### `docs/api/CLI_REFERENCE.md` (new)

All subcommands grouped by area (run, goal, market, feature, telemetry, doctor, configure). One-line description + minimal example for each. Keep under 200 lines.

### `docs/api/INTEGRATION_GUIDE.md` (new)

Three sections: (1) MCP bridge setup (enable `mcp` feature, configure endpoint); (2) authority delegation — how to grant `financial_operations` to an external agent; (3) Claude API app example (Python snippet calling `urace_plan` and `urace_run_cycle` tools with correct delegation headers).

## Acceptance criteria

```sh
cargo doc --no-deps -p urace-mcp 2>&1 | grep -c "warning:" | xargs -I{} test {} -eq 0
test -f docs/api/MCP_TOOLS.md
test -f docs/api/CLI_REFERENCE.md
test -f docs/api/INTEGRATION_GUIDE.md
grep -q "authority_scope_for_tool" docs/api/MCP_TOOLS.md
```

## Why this is not a rabbit hole

`urace-mcp/src/tools.rs` exports tools with §62z scope classification. Third-party integrators building against the MCP interface have no documentation of which tools require which authority scopes, what error variants they can receive, or how to set up `financial_operations` delegation. This sprint documents the existing API surface — no new production code — so integrators can build correctly against the authority boundary.

## Dependencies

Sprint 120, Sprint G-11 (per-tool §62z scope mapping)
