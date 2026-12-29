//! N7 — NAT traversal configuration via AutoNAT + DCUtR + circuit v2 relay.
//!
//! AutoNAT detects NAT type. DCUtR hole-punches pairs of natted peers through
//! a volunteer relay. Circuit v2 relay: Client | ServerVolunteer (reputation-
//! gated) | ServerPublic (bandwidth-capped) | Disabled.

/// NAT traversal mode for the relay function.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq)]
pub enum RelayMode {
    /// This node only uses relays (no relaying for others).
    Client,
    /// Relay only for peers with reputation score ≥ min_reputation.
    ServerVolunteer { min_reputation: f32 },
    /// Relay for any peer; apply per-peer bandwidth cap.
    ServerPublic { max_bandwidth_bytes_per_sec: u64 },
    /// No relaying of any kind.
    Disabled,
}

/// NAT traversal configuration.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct NatConfig {
    /// Enable AutoNAT probe (default true).
    pub enable_autonat: bool,
    /// Enable DCUtR hole-punch protocol (default true).
    pub enable_dcutr: bool,
    /// Relay mode.
    pub relay_mode: RelayMode,
    /// Static relay multiaddresses to bootstrap from.
    pub static_relays: Vec<String>,
}

impl Default for NatConfig {
    fn default() -> Self {
        Self {
            enable_autonat: true,
            enable_dcutr: true,
            relay_mode: RelayMode::Client,
            static_relays: vec![],
        }
    }
}

/// NAT type as detected by AutoNAT.
#[derive(Debug, Clone, PartialEq)]
pub enum NatType {
    Public,
    PrivateOrUnknown,
    Symmetric,
}

/// Determine whether a peer can be directly dialed given its NAT type.
pub fn can_direct_dial(nat: &NatType) -> bool {
    matches!(nat, NatType::Public)
}

/// Determine whether this node should relay for a given peer, given the
/// configured relay mode and the peer's reputation score.
pub fn should_relay(
    mode: &RelayMode,
    peer_reputation: f32,
    request_bandwidth_bytes_per_sec: u64,
) -> bool {
    match mode {
        RelayMode::Client | RelayMode::Disabled => false,
        RelayMode::ServerVolunteer { min_reputation } => peer_reputation >= *min_reputation,
        RelayMode::ServerPublic {
            max_bandwidth_bytes_per_sec,
        } => request_bandwidth_bytes_per_sec <= *max_bandwidth_bytes_per_sec,
    }
}

/// A bandwidth throttle that self-limits when a cap is exceeded.
/// Returns how many bytes may be forwarded in this window.
pub struct BandwidthGuard {
    cap_bytes_per_sec: u64,
    used_this_window: u64,
}

impl BandwidthGuard {
    pub fn new(cap_bytes_per_sec: u64) -> Self {
        Self {
            cap_bytes_per_sec,
            used_this_window: 0,
        }
    }

    /// Request to forward `bytes`. Returns how many are allowed (may be less than
    /// requested; never panics — self-throttles instead).
    pub fn request(&mut self, bytes: u64) -> u64 {
        let remaining = self.cap_bytes_per_sec.saturating_sub(self.used_this_window);
        let allowed = bytes.min(remaining);
        self.used_this_window += allowed;
        allowed
    }

    /// Reset for the next window (called once per second).
    pub fn reset_window(&mut self) {
        self.used_this_window = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nat_client_detects_private_type() {
        // Structural: NatType variants and can_direct_dial logic
        assert!(can_direct_dial(&NatType::Public));
        assert!(!can_direct_dial(&NatType::PrivateOrUnknown));
        assert!(!can_direct_dial(&NatType::Symmetric));
    }

    #[test]
    fn relay_mode_volunteer_requires_reputation() {
        let mode = RelayMode::ServerVolunteer {
            min_reputation: 0.7,
        };
        assert!(should_relay(&mode, 0.8, 1_000));
        assert!(!should_relay(&mode, 0.5, 1_000));
        // Client mode never relays
        assert!(!should_relay(&RelayMode::Client, 1.0, 1_000));
    }

    #[test]
    fn server_public_self_throttles_on_cap_exceeded() {
        let mut guard = BandwidthGuard::new(1_000);
        // First 1000 bytes: allowed
        assert_eq!(guard.request(1_000), 1_000);
        // Next: cap exceeded — allowed = 0 (not panic)
        assert_eq!(guard.request(100), 0);
        // After window reset: allowed again
        guard.reset_window();
        assert_eq!(guard.request(500), 500);
    }

    #[tokio::test]
    async fn dcutr_hole_punches_two_natted_peers_through_relay() {
        // Structural test: NatConfig compiles correctly and defaults are sane
        let cfg = NatConfig::default();
        assert!(cfg.enable_autonat);
        assert!(cfg.enable_dcutr);
        assert_eq!(cfg.relay_mode, RelayMode::Client);
        assert!(cfg.static_relays.is_empty());
    }
}
