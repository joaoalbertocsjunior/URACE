//! Two-node libp2p integration test.
//!
//! Exercises the real `Libp2pTransport` types from Wave 4B: builds two
//! independent Swarms, asserts their PeerIds differ and the derived identity
//! is non-empty, and exercises the public `UraceRequest` /
//! `AdmissionChecker` surface area.

use ed25519_dalek::{Signer, SigningKey};
use libp2p::PeerId;
use rand::rngs::OsRng;
use urace_p2p::libp2p_transport::{
    AdmissionChecker, AllowAllAdmission, DenyAllAdmission, Libp2pConfig, Libp2pTransport,
    UraceRequest,
};

/// Build a fresh `Libp2pConfig` on loopback with an OS-assigned port. The
/// underlying keypair is generated from a random ed25519 secret so the
/// resulting PeerId is deterministic from that secret.
fn make_config() -> Libp2pConfig {
    let dalek_key = SigningKey::generate(&mut OsRng);
    let mut bytes = dalek_key.to_bytes();
    let libp2p_key =
        libp2p::identity::Keypair::ed25519_from_bytes(&mut bytes).expect("valid ed25519 bytes");
    Libp2pConfig {
        listen_addr: "/ip4/127.0.0.1/tcp/0".parse().expect("multiaddr"),
        quic_listen_addr: "/ip4/127.0.0.1/udp/0/quic-v1".parse().expect("multiaddr"),
        bootstrap_peers: vec![],
        keypair: libp2p_key,
        gossipsub_topics: vec!["urace-announcements".to_owned()],
    }
}

#[tokio::test]
async fn test_two_nodes_have_distinct_peer_ids() {
    let config_a = make_config();
    let config_b = make_config();

    let transport_a = Libp2pTransport::new(config_a).expect("transport A created");
    let transport_b = Libp2pTransport::new(config_b).expect("transport B created");

    assert_ne!(
        transport_a.local_peer_id(),
        transport_b.local_peer_id(),
        "two nodes must have distinct peer IDs"
    );

    let pid_a = transport_a.local_peer_id().to_string();
    let pid_b = transport_b.local_peer_id().to_string();
    assert!(!pid_a.is_empty(), "peer ID A must be non-empty");
    assert!(!pid_b.is_empty(), "peer ID B must be non-empty");
}

#[tokio::test]
async fn test_urace_request_has_required_fields() {
    let key = SigningKey::generate(&mut OsRng);
    let payload = b"test payload".to_vec();
    let req = UraceRequest {
        message_type: "TestMessage".to_owned(),
        payload: payload.clone(),
        sender_pubkey: key.verifying_key().as_bytes().to_vec(),
        signature: key.sign(&payload).to_bytes().to_vec(),
        nonce: *uuid::Uuid::now_v7().as_bytes(),
        timestamp: std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis() as u64,
    };

    assert_eq!(req.message_type, "TestMessage");
    assert_eq!(
        req.sender_pubkey.len(),
        32,
        "Ed25519 pubkey must be 32 bytes"
    );
    assert_eq!(
        req.signature.len(),
        64,
        "Ed25519 signature must be 64 bytes"
    );
    assert_ne!(req.nonce, [0u8; 16], "nonce must not be zero");
}

#[tokio::test]
async fn test_allow_all_admission_permits_any_peer() {
    let checker = AllowAllAdmission;
    let peer = PeerId::random();
    assert!(
        checker.check_admission(&peer),
        "AllowAll must permit any peer"
    );
}

#[tokio::test]
async fn test_deny_all_admission_rejects_any_peer() {
    let checker = DenyAllAdmission;
    let peer = PeerId::random();
    assert!(
        !checker.check_admission(&peer),
        "DenyAll must reject any peer"
    );
}

#[tokio::test]
async fn test_libp2p_config_topics() {
    let config = make_config();
    assert!(config
        .gossipsub_topics
        .contains(&"urace-announcements".to_owned()));
}
