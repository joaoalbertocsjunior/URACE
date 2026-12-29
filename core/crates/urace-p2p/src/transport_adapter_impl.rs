//! `UdpTransportAdapter` — first concrete implementation of `TransportAdapter`.
//!
//! Wraps a synchronous `std::net::UdpSocket` to satisfy the connection-oriented
//! `TransportAdapter` contract over a connectionless UDP transport. Connections
//! are logical: `connect()` records a `handle_id → peer_addr` mapping without
//! sending any network traffic.
//!
//! # §3.2A ownership invariant
//! This adapter owns socket binding, addressing, and raw byte I/O.
//! It does NOT perform admission policy, identity verification, or trust
//! decisions. Callers must pass the returned `TransportHandle` through the
//! peer admission layer before dispatching execution rights.

use std::collections::HashMap;
use std::net::UdpSocket;
use std::time::Duration;

use parking_lot::Mutex;
use urace_types::{NetError, RawBytes, TransportAdapter, TransportHandle};

/// Maximum receive buffer size (matches `MAX_UDP_PAYLOAD` + headroom).
const RECV_BUF_SIZE: usize = 65_536;

/// Receive timeout. `recv()` returns `NetError::RecvFailed` after this elapses.
const RECV_TIMEOUT_SECS: u64 = 5;

/// Synchronous UDP adapter for the `TransportAdapter` trait.
///
/// One `UdpTransportAdapter` per bound address. Multiple logical "connections"
/// (handles) can be opened; they all share the same underlying socket because
/// UDP is connectionless.
pub struct UdpTransportAdapter {
    socket: UdpSocket,
    /// handle_id → peer_addr
    handles: Mutex<HashMap<String, String>>,
}

impl UdpTransportAdapter {
    /// Bind to `addr` (e.g. `"127.0.0.1:0"` to let the OS pick a free port).
    pub fn bind(addr: &str) -> Result<Self, NetError> {
        let socket = UdpSocket::bind(addr).map_err(|_| NetError::ConnectionRefused {
            addr: addr.to_string(),
        })?;
        socket
            .set_read_timeout(Some(Duration::from_secs(RECV_TIMEOUT_SECS)))
            .map_err(|e| NetError::RecvFailed(e.to_string()))?;
        Ok(Self {
            socket,
            handles: Mutex::new(HashMap::new()),
        })
    }

    /// Return the local address the socket is bound to.
    pub fn local_addr(&self) -> Result<std::net::SocketAddr, NetError> {
        self.socket
            .local_addr()
            .map_err(|e| NetError::RecvFailed(e.to_string()))
    }
}

impl TransportAdapter for UdpTransportAdapter {
    /// Record a logical connection to `peer_addr`. No network traffic is sent.
    fn connect(&self, peer_addr: &str) -> Result<TransportHandle, NetError> {
        let handle = TransportHandle {
            handle_id: uuid::Uuid::now_v7().to_string(),
            peer_addr: peer_addr.to_string(),
        };
        self.handles
            .lock()
            .insert(handle.handle_id.clone(), peer_addr.to_string());
        Ok(handle)
    }

    /// Send `bytes` to the peer associated with `handle`.
    fn send(&self, handle: &TransportHandle, bytes: &[u8]) -> Result<(), NetError> {
        let handles = self.handles.lock();
        let addr = handles
            .get(&handle.handle_id)
            .ok_or_else(|| NetError::HandleNotFound(handle.handle_id.clone()))?;
        self.socket
            .send_to(bytes, addr.as_str())
            .map_err(|e| NetError::SendFailed(e.to_string()))?;
        Ok(())
    }

    /// Block until a datagram arrives on this socket, then return the payload.
    ///
    /// Note: because UDP is connectionless, any datagram received on the bound
    /// socket is returned regardless of sender. The caller is responsible for
    /// correlating the returned bytes to a specific handle if needed.
    fn recv(&self, handle: &TransportHandle) -> Result<RawBytes, NetError> {
        if !self.handles.lock().contains_key(&handle.handle_id) {
            return Err(NetError::HandleNotFound(handle.handle_id.clone()));
        }
        let mut buf = vec![0u8; RECV_BUF_SIZE];
        let (n, _from) = self
            .socket
            .recv_from(&mut buf)
            .map_err(|e| NetError::RecvFailed(e.to_string()))?;
        buf.truncate(n);
        Ok(buf)
    }

    /// Remove the logical connection. Idempotent — returns `Ok(())` even if
    /// the handle was not present (already disconnected or never connected).
    fn disconnect(&self, handle: TransportHandle) -> Result<(), NetError> {
        self.handles.lock().remove(&handle.handle_id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn adapter() -> UdpTransportAdapter {
        UdpTransportAdapter::bind("127.0.0.1:0").expect("bind should succeed on loopback")
    }

    #[test]
    fn connect_returns_handle_with_peer_addr() {
        let a = adapter();
        let handle = a.connect("127.0.0.1:9999").unwrap();
        assert_eq!(handle.peer_addr, "127.0.0.1:9999");
        assert!(!handle.handle_id.is_empty());
    }

    #[test]
    fn disconnect_is_idempotent() {
        let a = adapter();
        let handle = a.connect("127.0.0.1:9999").unwrap();
        // First disconnect
        a.disconnect(handle.clone()).unwrap();
        // Second disconnect — must not panic or return an error
        a.disconnect(handle).unwrap();
    }

    #[test]
    fn send_to_unknown_handle_returns_handle_not_found() {
        let a = adapter();
        let fake = TransportHandle {
            handle_id: "no-such-handle".to_string(),
            peer_addr: "127.0.0.1:9999".to_string(),
        };
        let err = a.send(&fake, b"hello").unwrap_err();
        assert!(
            matches!(err, NetError::HandleNotFound(ref id) if id == "no-such-handle"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn recv_on_unknown_handle_returns_handle_not_found() {
        let a = adapter();
        let fake = TransportHandle {
            handle_id: "ghost-handle".to_string(),
            peer_addr: "127.0.0.1:9999".to_string(),
        };
        let err = a.recv(&fake).unwrap_err();
        assert!(
            matches!(err, NetError::HandleNotFound(ref id) if id == "ghost-handle"),
            "unexpected error: {err}"
        );
    }

    #[test]
    fn bind_to_loopback_succeeds() {
        let a = UdpTransportAdapter::bind("127.0.0.1:0").unwrap();
        let addr = a.local_addr().unwrap();
        assert!(addr.port() > 0, "OS should assign a non-zero port");
    }
}
