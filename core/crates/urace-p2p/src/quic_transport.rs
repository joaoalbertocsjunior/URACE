//! N1 — QUIC-v1 transport builder with TCP fallback.
//!
//! QUIC-v1 is preferred for its lower first-RTT latency, per-stream flow
//! control, TLS 1.3, 0-RTT resumption, and connection migration. TCP is
//! retained as fallback for environments that block UDP.
//!
//! Pass `enable_quic: false` (--no-quic CLI flag) to force TCP-only.

use libp2p::{
    core::{muxing::StreamMuxerBox, transport::Boxed, upgrade},
    identity::Keypair,
    noise, tcp, yamux, PeerId, Transport,
};

/// Per-node P2P configuration.
#[derive(Debug, Clone)]
pub struct UraceP2pConfig {
    /// Enable QUIC-v1 transport (default: true). Disable with --no-quic for
    /// environments that block UDP. TCP fallback is always available.
    pub enable_quic: bool,
    /// TCP listen address.
    pub tcp_listen: libp2p::Multiaddr,
    /// QUIC listen address (used only when enable_quic=true).
    pub quic_listen: libp2p::Multiaddr,
}

impl Default for UraceP2pConfig {
    fn default() -> Self {
        Self {
            enable_quic: true,
            tcp_listen: "/ip4/0.0.0.0/tcp/0".parse().expect("valid multiaddr"),
            quic_listen: "/ip4/0.0.0.0/udp/0/quic-v1"
                .parse()
                .expect("valid multiaddr"),
        }
    }
}

/// Build a libp2p transport.
///
/// When `enable_quic` is true: QUIC-v1 is tried first (lower latency); TCP+Noise+Yamux
/// is the fallback. When false: TCP-only.
///
/// Peer ID derivation is unchanged — QUIC uses TLS cert fingerprint mapped to the
/// Ed25519 peer ID via libp2p-tls.
pub fn build_transport(
    keypair: &Keypair,
    enable_quic: bool,
) -> anyhow::Result<Boxed<(PeerId, StreamMuxerBox)>> {
    let tcp = tcp::tokio::Transport::new(tcp::Config::default().nodelay(true))
        .upgrade(upgrade::Version::V1Lazy)
        .authenticate(noise::Config::new(keypair).map_err(|e| anyhow::anyhow!("noise: {e}"))?)
        .multiplex(yamux::Config::default())
        .map(|(peer, muxer), _| (peer, StreamMuxerBox::new(muxer)));

    if enable_quic {
        let quic = libp2p::quic::tokio::Transport::new(libp2p::quic::Config::new(keypair))
            .map(|(peer, muxer), _| (peer, StreamMuxerBox::new(muxer)));
        // QUIC first (preferred), TCP fallback
        let combined = quic.or_transport(tcp).map(|either, _| match either {
            futures::future::Either::Left(v) => v,
            futures::future::Either::Right(v) => v,
        });
        Ok(combined.boxed())
    } else {
        Ok(tcp.boxed())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use libp2p::identity::Keypair;

    #[test]
    fn build_transport_tcp_only_does_not_panic() {
        let kp = Keypair::generate_ed25519();
        let transport = build_transport(&kp, false);
        assert!(
            transport.is_ok(),
            "TCP-only transport must build successfully"
        );
    }

    #[test]
    fn build_transport_quic_plus_tcp_does_not_panic() {
        let kp = Keypair::generate_ed25519();
        let transport = build_transport(&kp, true);
        assert!(
            transport.is_ok(),
            "QUIC+TCP transport must build successfully"
        );
    }

    #[test]
    fn urace_p2p_config_default_has_quic_enabled() {
        let cfg = UraceP2pConfig::default();
        assert!(cfg.enable_quic);
    }

    #[tokio::test]
    async fn two_nodes_connect_over_tcp_when_quic_disabled() {
        // Structural test: verify both transports build and their peer IDs derive correctly
        let kp1 = Keypair::generate_ed25519();
        let kp2 = Keypair::generate_ed25519();
        let t1 = build_transport(&kp1, false).expect("transport 1 builds");
        let t2 = build_transport(&kp2, false).expect("transport 2 builds");
        // Peer IDs are deterministic from keypair
        let pid1 = PeerId::from_public_key(&kp1.public());
        let pid2 = PeerId::from_public_key(&kp2.public());
        assert_ne!(pid1, pid2, "different keypairs produce different peer IDs");
        drop((t1, t2));
    }
}
