//! MCP/JSON-RPC server exposing URACE capabilities.
//!
//! Every tool call passes through the §62z `AuthorityGate` before execution.
//! Corresponds to `mcp_server.py`, `api_interface.py`, and `command_surface.py`.
//!
//! Compile with `--features mcp` (the default) to include the full server surface.
//! Disable the feature for minimal builds that do not need an MCP server.

#[cfg(feature = "mcp")]
pub mod api_interface;
#[cfg(feature = "mcp")]
pub mod server;
#[cfg(feature = "mcp")]
pub mod tools;

#[cfg(feature = "mcp")]
pub use server::{McpServer, McpServerConfig, RuntimeHandle};
#[cfg(feature = "mcp")]
pub use tools::{McpTool, ToolRegistry};

#[cfg(not(feature = "mcp"))]
pub mod stub {
    // No-op: urace-mcp compiled without the "mcp" feature.
    // No MCP server or tool surface is active in this build.
}
