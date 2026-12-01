//! R-7: Peer exchange protocol — JSON-line codec + message handler.
//!
//! Each message is serialised as a single JSON line (no framing headers).
//! The handler integrates with the KademliaTable routing table and the
//! AdmissionGate to ensure only admitted peers influence routing state.

use crate::kademlia::{KademliaTable, NodeInfo};
use crate::peer_discovery::AdmissionGate;
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, VecDeque};

// ── M71: Gossip flood protection ──────────────────────────────────────────────

/// Default maximum gossip messages accepted from a single peer per window.
pub const GOSSIP_THROTTLE_DEFAULT_MAX: usize = 20;
/// Default rolling window length in seconds.
pub const GOSSIP_THROTTLE_DEFAULT_WINDOW_SECS: u64 = 60;

/// Rolling-window per-peer gossip rate limiter.
///
/// Tracks message timestamps per peer_id in a sliding window.
/// If a peer sends more than `max_per_window` messages within
/// `window_secs`, `should_accept` returns `false` and the message
/// must be dropped.
pub struct GossipThrottle {
    windows: HashMap<String, VecDeque<u64>>, // peer_id → timestamps (secs)
    window_secs: u64,
    max_per_window: usize,
}

impl GossipThrottle {
    /// Create a new throttle with the given window and limit.
    pub fn new(window_secs: u64, max_per_window: usize) -> Self {
        GossipThrottle {
            windows: HashMap::new(),
            window_secs,
            max_per_window,
        }
    }

    /// Returns `true` if the message from `peer_id` at `now_secs` should be
    /// accepted; `false` if the peer has exceeded its rate limit.
    ///
    /// When accepted, the timestamp is recorded for future checks.
    pub fn should_accept(&mut self, peer_id: &str, now_secs: u64) -> bool {
        self.prune(now_secs);
        let queue = self.windows.entry(peer_id.to_string()).or_default();
        if queue.len() >= self.max_per_window {
            return false;
        }
        queue.push_back(now_secs);
        true
    }

    /// Remove timestamps older than `window_secs` from all queues.
    fn prune(&mut self, now_secs: u64) {
        let cutoff = now_secs.saturating_sub(self.window_secs);
        for queue in self.windows.values_mut() {
            while queue.front().is_some_and(|&t| t <= cutoff) {
                queue.pop_front();
            }
        }
    }
}

/// Wire messages for the URACE peer exchange protocol.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum PeerExchangeMsg {
    Ping {
        from_peer_id: String,
        seq: u64,
    },
    Pong {
        from_peer_id: String,
        seq: u64,
    },
    PeerList {
        peers: Vec<NodeInfo>,
    },
    SealVoteRequest {
        seal_hash: String,
    },
    /// `signature_hex` is an Ed25519 signature over `b"seal-vote:" + seal_hash`.
    /// Empty string only when no signing key is available (test / stub mode).
    SealVoteResponse {
        seal_hash: String,
        signature_hex: String,
    },
}

/// Codec for peer exchange messages — serialize/deserialize via serde_json.
///
/// Each message is a single JSON line (`\n`-terminated).
pub struct PeerExchangeCodec;

impl PeerExchangeCodec {
    /// Serialise a message to a JSON line.
    pub fn encode(msg: &PeerExchangeMsg) -> Result<String, serde_json::Error> {
        serde_json::to_string(msg)
    }

    /// Deserialise a JSON line into a message.
    pub fn decode(line: &str) -> Result<PeerExchangeMsg, serde_json::Error> {
        serde_json::from_str(line.trim())
    }
}

/// Handle an incoming `PeerExchangeMsg`.
///
/// `signing_key` — if `Some`, used to produce an Ed25519 signature on
/// `SealVoteRequest` responses.  Pass `None` only in tests / stub mode.
///
/// Security: `PeerList` entries are only added to the routing table if the
/// originating peer_id is admitted by the `AdmissionGate`.
pub fn handle_message(
    msg: PeerExchangeMsg,
    table: &mut KademliaTable,
    gate: &AdmissionGate,
    signing_key: Option<&SigningKey>,
) -> Option<PeerExchangeMsg> {
    match msg {
        PeerExchangeMsg::Ping { from_peer_id, seq } => {
            Some(PeerExchangeMsg::Pong { from_peer_id, seq })
        }
        PeerExchangeMsg::Pong { .. } => None,
        PeerExchangeMsg::PeerList { peers } => {
            for node in peers {
                if gate.is_admitted(&node.peer_id) {
                    table.add(node);
                }
            }
            None
        }
        PeerExchangeMsg::SealVoteRequest { seal_hash } => {
            let signature_hex = match signing_key {
                Some(key) => {
                    let mut msg_bytes = b"seal-vote:".to_vec();
                    msg_bytes.extend_from_slice(seal_hash.as_bytes());
                    let sig = key.sign(&msg_bytes);
                    hex::encode(sig.to_bytes())
                }
                None => String::new(),
            };
            Some(PeerExchangeMsg::SealVoteResponse {
                seal_hash,
                signature_hex,
            })
        }
        PeerExchangeMsg::SealVoteResponse { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kademlia::KademliaTable;
    use crate::peer_discovery::AdmissionGate;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    // ── M71 throttle tests ────────────────────────────────────────────────────

    #[test]
    fn throttle_blocks_at_limit() {
        let mut throttle = GossipThrottle::new(60, 3);
        let peer = "peer-flood";
        let now = 1_000_000u64;
        assert!(throttle.should_accept(peer, now), "1st message accepted");
        assert!(throttle.should_accept(peer, now), "2nd message accepted");
        assert!(throttle.should_accept(peer, now), "3rd message accepted");
        assert!(
            !throttle.should_accept(peer, now),
            "4th message must be blocked (limit=3)"
        );
    }

    #[test]
    fn throttle_allows_after_window() {
        let mut throttle = GossipThrottle::new(60, 3);
        let peer = "peer-window";
        let t0 = 1_000_000u64;
        // Fill the window.
        for _ in 0..3 {
            throttle.should_accept(peer, t0);
        }
        assert!(!throttle.should_accept(peer, t0), "still blocked at t0");

        // Advance time past the window (61 seconds later).
        let t1 = t0 + 61;
        assert!(
            throttle.should_accept(peer, t1),
            "must be accepted after window expires"
        );
    }

    fn make_node(id: &str) -> NodeInfo {
        NodeInfo::new(id, "127.0.0.1:0")
    }

    #[test]
    fn test_codec_roundtrip() {
        let msg = PeerExchangeMsg::Ping {
            from_peer_id: "peer-a".into(),
            seq: 42,
        };
        let line = PeerExchangeCodec::encode(&msg).unwrap();
        let decoded = PeerExchangeCodec::decode(&line).unwrap();
        match decoded {
            PeerExchangeMsg::Ping { from_peer_id, seq } => {
                assert_eq!(from_peer_id, "peer-a");
                assert_eq!(seq, 42);
            }
            _ => panic!("wrong variant"),
        }
    }

    #[test]
    fn test_ping_returns_pong() {
        let gate = AdmissionGate::new();
        // Use with_min_collateral(0): this test is about Ping/Pong, not collateral.
        let mut table = KademliaTable::with_min_collateral("self", 0);
        let msg = PeerExchangeMsg::Ping {
            from_peer_id: "peer-b".into(),
            seq: 1,
        };
        let resp = handle_message(msg, &mut table, &gate, None);
        assert!(matches!(resp, Some(PeerExchangeMsg::Pong { seq: 1, .. })));
    }

    #[test]
    fn test_peer_list_only_admits_admitted_peers() {
        let gate = AdmissionGate::new();
        gate.admit("peer-admitted", 1);
        // Use with_min_collateral(0): this test is about AdmissionGate filtering, not collateral.
        let mut table = KademliaTable::with_min_collateral("self", 0);
        let peers = vec![make_node("peer-admitted"), make_node("peer-unknown")];
        let msg = PeerExchangeMsg::PeerList { peers };
        handle_message(msg, &mut table, &gate, None);
        let target_id = crate::kademlia::peer_id_to_node_id("peer-admitted");
        let closest = table.closest(&target_id, 10);
        assert!(
            closest.iter().any(|n| n.peer_id == "peer-admitted"),
            "admitted peer should be in routing table"
        );
    }

    #[test]
    fn test_seal_vote_unsigned_stub() {
        let gate = AdmissionGate::new();
        let mut table = KademliaTable::with_min_collateral("self", 0);
        let msg = PeerExchangeMsg::SealVoteRequest {
            seal_hash: "abc123".into(),
        };
        let resp = handle_message(msg, &mut table, &gate, None);
        match resp {
            Some(PeerExchangeMsg::SealVoteResponse {
                seal_hash,
                signature_hex,
            }) => {
                assert_eq!(seal_hash, "abc123");
                assert!(signature_hex.is_empty(), "no key → empty signature");
            }
            _ => panic!("expected SealVoteResponse"),
        }
    }

    #[test]
    fn test_seal_vote_signed() {
        let key = SigningKey::generate(&mut OsRng);
        let gate = AdmissionGate::new();
        let mut table = KademliaTable::with_min_collateral("self", 0);
        let msg = PeerExchangeMsg::SealVoteRequest {
            seal_hash: "deadbeef".into(),
        };
        let resp = handle_message(msg, &mut table, &gate, Some(&key));
        match resp {
            Some(PeerExchangeMsg::SealVoteResponse {
                seal_hash,
                signature_hex,
            }) => {
                assert_eq!(seal_hash, "deadbeef");
                assert_eq!(
                    signature_hex.len(),
                    128,
                    "Ed25519 sig = 64 bytes = 128 hex chars"
                );
                // Verify signature is valid.
                use ed25519_dalek::Verifier;
                let vk = key.verifying_key();
                let sig_bytes = hex::decode(&signature_hex).unwrap();
                let sig = ed25519_dalek::Signature::from_slice(&sig_bytes).unwrap();
                let mut msg_bytes = b"seal-vote:".to_vec();
                msg_bytes.extend_from_slice(seal_hash.as_bytes());
                vk.verify(&msg_bytes, &sig).expect("signature must verify");
            }
            _ => panic!("expected SealVoteResponse"),
        }
    }
}
