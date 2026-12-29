//! SPIFFE/SPIRE workload identity adapter.
//!
//! Provides SVID (SPIFFE Verifiable Identity Document) handling for URACE peers.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Svid {
    /// e.g. "spiffe://urace.dev/peer/abc123"
    pub spiffe_id: String,
    pub cert_pem: String,
    pub valid_until_secs: u64,
}

impl Svid {
    pub fn is_expired(&self) -> bool {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();
        self.valid_until_secs < now
    }
}

pub struct SpiffeAdapter {
    pub socket_path: Option<String>,
}

impl SpiffeAdapter {
    pub fn new(socket_path: Option<String>) -> Self {
        SpiffeAdapter { socket_path }
    }

    pub fn from_env() -> Self {
        let socket_path = std::env::var("SPIFFE_ENDPOINT_SOCKET")
            .ok()
            .filter(|s| !s.is_empty());
        SpiffeAdapter { socket_path }
    }

    /// Fetch current SVID. Without socket, returns a stub SVID with zero validity.
    pub fn fetch_svid(&self, peer_id: &str) -> Svid {
        tracing::warn!("SPIFFE stub in use — zero validity; not for production");
        Svid {
            spiffe_id: format!("spiffe://urace.dev/peer/{peer_id}"),
            cert_pem: "[stub-cert]".to_owned(),
            valid_until_secs: 0,
        }
    }

    pub fn is_stub(&self) -> bool {
        self.socket_path.is_none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spiffe_stub_cert_has_zero_validity() {
        let adapter = SpiffeAdapter::new(None);
        let svid = adapter.fetch_svid("test-peer");
        assert_eq!(svid.valid_until_secs, 0);
    }
}
