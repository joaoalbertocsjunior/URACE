use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Opaque handle to an open transport connection.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TransportHandle {
    pub handle_id: String, // uuid v7
    pub peer_addr: String,
}

#[derive(Debug, Error)]
pub enum NetError {
    #[error("connection to {addr} refused")]
    ConnectionRefused { addr: String },
    #[error("send failed: {0}")]
    SendFailed(String),
    #[error("receive failed: {0}")]
    RecvFailed(String),
    #[error("handle {0} not found or already disconnected")]
    HandleNotFound(String),
    #[error("message too large: {size} bytes exceeds limit {limit}")]
    MessageTooLarge { size: usize, limit: usize },
    #[error("encoding error: {0}")]
    Encode(String),
    #[error("decoding error: {0}")]
    Decode(String),
}

/// Owned raw bytes received from the network.
pub type RawBytes = Vec<u8>;

/// Universal transport contract.
///
/// # §3.2A ownership invariant
/// Implementations own peer discovery, addressing, and encrypted stream transport.
/// They NEVER own peer admission policy, identity verification, or trust decisions.
///
/// A successful `connect()` does NOT grant admission — the caller must pass
/// the resulting `TransportHandle` through `PeerAdmissionContract::evaluate()`
/// before dispatching any execution rights.
pub trait TransportAdapter: Send + Sync {
    /// Open a connection to `peer_addr`. Returns a handle on success.
    fn connect(&self, peer_addr: &str) -> Result<TransportHandle, NetError>;

    /// Send raw bytes on an open connection.
    fn send(&self, handle: &TransportHandle, bytes: &[u8]) -> Result<(), NetError>;

    /// Receive the next available message on an open connection.
    /// Blocks until a message is available or an error occurs.
    fn recv(&self, handle: &TransportHandle) -> Result<RawBytes, NetError>;

    /// Close and release a connection. Idempotent — calling on an already-closed
    /// handle returns Ok(()).
    fn disconnect(&self, handle: TransportHandle) -> Result<(), NetError>;
}
