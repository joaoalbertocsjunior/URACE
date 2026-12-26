# urace-mcp

## Role
MCP/JSON-RPC server exposing URACE capabilities behind the §62z authority gate.

## Entry points
- src/lib.rs — exports.
- src/server.rs — axum JSON-RPC server.
- src/api_interface.rs — public MCP API shape.
- src/tools.rs — tool definitions exposed to MCP clients.

## Local commands
cd core && cargo build -p urace-mcp -j1
cd core && cargo test --lib -p urace-mcp -j1

## Pitfalls
- Feature `mcp` is default-on; minimal builds disable it. Do not reference server symbols from code paths that must compile without the feature.
- All tool calls must pass through the §62z authority gate — never bypass GovernanceGuard. Reserved phrases (`override/bypass/ignore authority`) trigger rejection.
- axum 0.7; handler signatures changed from 0.6 — do not copy old examples.
