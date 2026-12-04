//! libp2p transport/discovery adapter — Tier 3 optional.
//! Feature flag: `libp2p`
//!
//! License note: libp2p (Rust) is MIT/Apache-2.0 — no coupling constraint.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum LibP2PAdapterError {
    #[error("libp2p adapter not enabled — compile with feature 'libp2p'")]
    NotEnabled,
    #[error("dial failed for peer {peer_id}: {reason}")]
    DialFailed { peer_id: String, reason: String },
    #[error("peer {0} not reachable")]
    PeerUnreachable(String),
}

/// Wraps libp2p peer discovery and dialing for URACE's P2P transport layer.
pub trait LibP2PDiscoveryAdapter: Send + Sync {
    /// Announce this node's presence on a topic (e.g., rendezvous point).
    fn announce(&self, peer_id: &str, multiaddr: &str) -> Result<(), LibP2PAdapterError>;
    /// Discover peers subscribed to a topic.
    fn find_peers(&self, topic: &str) -> Result<Vec<String>, LibP2PAdapterError>;
    /// Dial a known peer at a multiaddr.
    fn dial(&self, peer_id: &str, multiaddr: &str) -> Result<(), LibP2PAdapterError>;
}

/// No-op implementation — returns `NotEnabled` for all calls.
pub struct NoOpLibP2PDiscoveryAdapter;

impl LibP2PDiscoveryAdapter for NoOpLibP2PDiscoveryAdapter {
    fn announce(&self, _peer_id: &str, _multiaddr: &str) -> Result<(), LibP2PAdapterError> {
        Err(LibP2PAdapterError::NotEnabled)
    }
    fn find_peers(&self, _topic: &str) -> Result<Vec<String>, LibP2PAdapterError> {
        Err(LibP2PAdapterError::NotEnabled)
    }
    fn dial(&self, _peer_id: &str, _multiaddr: &str) -> Result<(), LibP2PAdapterError> {
        Err(LibP2PAdapterError::NotEnabled)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_op_libp2p_returns_not_enabled() {
        let adapter = NoOpLibP2PDiscoveryAdapter;
        assert!(matches!(
            adapter.announce("peer-1", "/ip4/127.0.0.1/tcp/4001"),
            Err(LibP2PAdapterError::NotEnabled)
        ));
        assert!(matches!(
            adapter.find_peers("urace/v1"),
            Err(LibP2PAdapterError::NotEnabled)
        ));
        assert!(matches!(
            adapter.dial("peer-1", "/ip4/127.0.0.1/tcp/4001"),
            Err(LibP2PAdapterError::NotEnabled)
        ));
    }
}
