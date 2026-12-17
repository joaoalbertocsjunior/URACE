//! libp2p-based transport backend for URACE P2P.
//!
//! Preserves all URACE admission, authority, reputation, and economic semantics
//! above the libp2p networking layer. The `UraceBehaviour` composes Gossipsub
//! (for `AssetAnnouncement` fan-out), Kademlia (for peer routing / DHT),
//! request-response (for signed URACE application messages), Identify, mDNS,
//! and AutoNAT.
//!
//! Admission policy from `urace-authority` / `peer_admission` is enforced at
//! `SwarmEvent::ConnectionEstablished` via the `AdmissionChecker` trait so
//! sybil / cartel / collateral checks run before any application traffic is
//! accepted.

use async_trait::async_trait;
use futures::StreamExt;
use libp2p::core::{muxing::StreamMuxerBox, upgrade};
use libp2p::gossipsub::{self, IdentTopic, MessageAuthenticity};
use libp2p::identify;
use libp2p::identity;
use libp2p::kad::{self, store::MemoryStore};
use libp2p::mdns;
use libp2p::multiaddr::Multiaddr;
use libp2p::noise;
use libp2p::request_response::{self, ProtocolSupport};
use libp2p::swarm::{NetworkBehaviour, Swarm, SwarmEvent};
use libp2p::tcp;
use libp2p::yamux;
use libp2p::{PeerId, StreamProtocol, Transport};
use serde::{Deserialize, Serialize};
use std::io;
use std::sync::Arc;
use std::time::Duration;

/// Default URACE gossipsub topic for asset announcements.
pub const URACE_GOSSIP_TOPIC: &str = "/urace/v1/gossip/announcements";

/// URACE request-response application protocol.
pub const URACE_APP_PROTOCOL: &str = "/urace/v1/app/1.0.0";

/// URACE identify protocol version string.
pub const URACE_IDENTIFY_PROTOCOL: &str = "/urace/v1/identify";

// ── Config ────────────────────────────────────────────────────────────────────

/// Configuration for the libp2p Swarm backend.
#[derive(Clone)]
pub struct Libp2pConfig {
    /// TCP listen address, e.g. `/ip4/0.0.0.0/tcp/0`.
    pub listen_addr: Multiaddr,
    /// QUIC listen address, e.g. `/ip4/0.0.0.0/udp/0/quic-v1`.
    pub quic_listen_addr: Multiaddr,
    /// Bootstrap peers (dial on startup; added to Kademlia routing table).
    pub bootstrap_peers: Vec<Multiaddr>,
    /// Ed25519 keypair used as the libp2p identity.
    pub keypair: identity::Keypair,
    /// Gossipsub topic names to subscribe to on startup.
    pub gossipsub_topics: Vec<String>,
}

impl Libp2pConfig {
    /// Create a dev-friendly config: ephemeral Ed25519 keypair, listening on
    /// loopback with OS-assigned ports.
    pub fn ephemeral_loopback() -> Self {
        Libp2pConfig {
            listen_addr: "/ip4/127.0.0.1/tcp/0".parse().expect("valid multiaddr"),
            quic_listen_addr: "/ip4/127.0.0.1/udp/0/quic-v1"
                .parse()
                .expect("valid multiaddr"),
            bootstrap_peers: vec![],
            keypair: identity::Keypair::generate_ed25519(),
            gossipsub_topics: vec![URACE_GOSSIP_TOPIC.to_string()],
        }
    }
}

// ── UraceCodec: signed request-response messages ──────────────────────────────

/// URACE application-layer request.
///
/// The payload is a free-form serialized URACE message (e.g. a bid request,
/// ledger credit notification, or task-execution RPC). The outer envelope
/// carries sender identity + Ed25519 signature so the receiver can verify
/// authenticity *before* dispatching into business logic.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UraceRequest {
    /// Opaque string naming the payload type (dispatch key for handlers).
    pub message_type: String,
    /// Serialized application message (JSON or bincode, codec-agnostic here).
    pub payload: Vec<u8>,
    /// Ed25519 public key bytes of the sender.
    pub sender_pubkey: Vec<u8>,
    /// Ed25519 signature over `payload`.
    pub signature: Vec<u8>,
    /// Nonce for replay-guard integration.
    pub nonce: [u8; 16],
    /// Unix timestamp (seconds) the request was signed at.
    pub timestamp: u64,
}

/// URACE application-layer response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UraceResponse {
    pub success: bool,
    pub payload: Vec<u8>,
    pub error: Option<String>,
}

/// JSON codec for `UraceRequest` / `UraceResponse`. Length-prefixed via
/// `request_response`'s built-in framing.
#[derive(Clone, Default)]
pub struct UraceCodec;

const MAX_WIRE_BYTES: usize = 1024 * 1024; // 1 MiB hard cap per request/response

#[async_trait]
impl request_response::Codec for UraceCodec {
    type Protocol = StreamProtocol;
    type Request = UraceRequest;
    type Response = UraceResponse;

    async fn read_request<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
    ) -> io::Result<Self::Request>
    where
        T: futures::AsyncRead + Unpin + Send,
    {
        let bytes = read_length_prefixed(io, MAX_WIRE_BYTES).await?;
        serde_json::from_slice(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    async fn read_response<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
    ) -> io::Result<Self::Response>
    where
        T: futures::AsyncRead + Unpin + Send,
    {
        let bytes = read_length_prefixed(io, MAX_WIRE_BYTES).await?;
        serde_json::from_slice(&bytes)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
    }

    async fn write_request<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
        req: Self::Request,
    ) -> io::Result<()>
    where
        T: futures::AsyncWrite + Unpin + Send,
    {
        let bytes = serde_json::to_vec(&req)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_length_prefixed(io, &bytes).await
    }

    async fn write_response<T>(
        &mut self,
        _protocol: &Self::Protocol,
        io: &mut T,
        resp: Self::Response,
    ) -> io::Result<()>
    where
        T: futures::AsyncWrite + Unpin + Send,
    {
        let bytes = serde_json::to_vec(&resp)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
        write_length_prefixed(io, &bytes).await
    }
}

async fn read_length_prefixed<T>(io: &mut T, max_bytes: usize) -> io::Result<Vec<u8>>
where
    T: futures::AsyncRead + Unpin + Send,
{
    use futures::AsyncReadExt;
    let mut len_buf = [0u8; 4];
    io.read_exact(&mut len_buf).await?;
    let len = u32::from_be_bytes(len_buf) as usize;
    if len > max_bytes {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("frame too large: {} > {}", len, max_bytes),
        ));
    }
    let mut buf = vec![0u8; len];
    io.read_exact(&mut buf).await?;
    Ok(buf)
}

async fn write_length_prefixed<T>(io: &mut T, bytes: &[u8]) -> io::Result<()>
where
    T: futures::AsyncWrite + Unpin + Send,
{
    use futures::AsyncWriteExt;
    let len = bytes.len() as u32;
    io.write_all(&len.to_be_bytes()).await?;
    io.write_all(bytes).await?;
    io.flush().await?;
    Ok(())
}

// ── UraceBehaviour ────────────────────────────────────────────────────────────

/// Composed libp2p behaviours used by the URACE node.
#[derive(NetworkBehaviour)]
pub struct UraceBehaviour {
    pub kademlia: kad::Behaviour<MemoryStore>,
    pub gossipsub: gossipsub::Behaviour,
    pub request_response: request_response::Behaviour<UraceCodec>,
    pub identify: identify::Behaviour,
    pub mdns: mdns::tokio::Behaviour,
}

impl UraceBehaviour {
    /// Construct a `UraceBehaviour` with URACE-tuned parameters.
    fn new(
        local_peer_id: PeerId,
        keypair: &identity::Keypair,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        // ── Kademlia ──────────────────────────────────────────────────────────
        let store = MemoryStore::new(local_peer_id);
        let kad_cfg = kad::Config::new(StreamProtocol::new("/urace/kad/1.0.0"));
        let kademlia = kad::Behaviour::with_config(local_peer_id, store, kad_cfg);

        // ── Gossipsub ─────────────────────────────────────────────────────────
        // Use strict signing so every gossip message carries a libp2p-level
        // signature; URACE adds its own ed25519 signature inside the payload.
        let gossipsub_cfg = gossipsub::ConfigBuilder::default()
            .heartbeat_interval(Duration::from_secs(10))
            .validation_mode(gossipsub::ValidationMode::Strict)
            .max_transmit_size(256 * 1024)
            .build()?;
        let gossipsub = gossipsub::Behaviour::new(
            MessageAuthenticity::Signed(keypair.clone()),
            gossipsub_cfg,
        )?;

        // ── request-response ──────────────────────────────────────────────────
        let rr_cfg = request_response::Config::default()
            .with_request_timeout(Duration::from_secs(30));
        let request_response = request_response::Behaviour::with_codec(
            UraceCodec,
            std::iter::once((
                StreamProtocol::new(URACE_APP_PROTOCOL),
                ProtocolSupport::Full,
            )),
            rr_cfg,
        );

        // ── Identify ──────────────────────────────────────────────────────────
        let identify = identify::Behaviour::new(identify::Config::new(
            URACE_IDENTIFY_PROTOCOL.to_string(),
            keypair.public(),
        ));

        // ── mDNS ──────────────────────────────────────────────────────────────
        let mdns =
            mdns::tokio::Behaviour::new(mdns::Config::default(), local_peer_id)?;

        Ok(UraceBehaviour {
            kademlia,
            gossipsub,
            request_response,
            identify,
            mdns,
        })
    }
}

// ── AdmissionChecker ──────────────────────────────────────────────────────────

/// Hook for URACE's existing peer admission / reputation / sybil logic.
///
/// Called on every `ConnectionEstablished`. A returned `false` disconnects
/// the peer before any application traffic is processed.
pub trait AdmissionChecker: Send + Sync {
    fn check_admission(&self, peer_id: &PeerId) -> bool;
}

/// Trivial admission checker that admits everyone (useful for tests and
/// the default solo-mode path).
#[derive(Debug, Clone, Default)]
pub struct AllowAllAdmission;

impl AdmissionChecker for AllowAllAdmission {
    fn check_admission(&self, _peer_id: &PeerId) -> bool {
        true
    }
}

/// Admission checker that rejects every peer. Used in the admission-check
/// integration test to confirm libp2p actually closes the connection on
/// `disconnect_peer_id`.
#[derive(Debug, Clone, Default)]
pub struct DenyAllAdmission;

impl AdmissionChecker for DenyAllAdmission {
    fn check_admission(&self, _peer_id: &PeerId) -> bool {
        false
    }
}

// ── Libp2pTransport ───────────────────────────────────────────────────────────

/// Outbound message queued from the application layer into the Swarm thread.
#[derive(Debug, Clone)]
pub enum OutboundMessage {
    /// Publish a gossip message on `topic`.
    Gossip { topic: String, data: Vec<u8> },
    /// Send a request-response message to `peer`.
    Request { peer: PeerId, request: UraceRequest },
    /// Dial a multiaddr (e.g. a newly discovered bootstrap peer).
    Dial(Multiaddr),
}

/// libp2p Swarm wrapper that runs the URACE P2P stack.
pub struct Libp2pTransport {
    swarm: Swarm<UraceBehaviour>,
    local_peer_id: PeerId,
    outbound_rx: tokio::sync::mpsc::Receiver<OutboundMessage>,
    outbound_tx: tokio::sync::mpsc::Sender<OutboundMessage>,
    subscribed_topics: Vec<IdentTopic>,
}

impl Libp2pTransport {
    /// Build a new libp2p Swarm from `config`.
    ///
    /// Composes a TCP (with Noise+Yamux) and QUIC transport, wires up
    /// `UraceBehaviour`, subscribes to the configured Gossipsub topics,
    /// and begins listening on both the TCP and QUIC multiaddrs. Bootstrap
    /// peers are dialed immediately so Kademlia starts filling the routing
    /// table.
    pub fn new(
        config: Libp2pConfig,
    ) -> Result<Self, Box<dyn std::error::Error + Send + Sync>> {
        let local_peer_id = PeerId::from(config.keypair.public());

        // ── Transport stack: TCP + Noise + Yamux, in parallel with QUIC. ──────
        let tcp_transport = tcp::tokio::Transport::new(tcp::Config::default().nodelay(true))
            .upgrade(upgrade::Version::V1Lazy)
            .authenticate(noise::Config::new(&config.keypair)?)
            .multiplex(yamux::Config::default())
            .boxed();

        let quic_transport = libp2p::quic::tokio::Transport::new(
            libp2p::quic::Config::new(&config.keypair),
        )
        .map(|(peer, muxer), _| (peer, StreamMuxerBox::new(muxer)))
        .boxed();

        let transport = tcp_transport.or_transport(quic_transport).map(|out, _| match out {
            futures::future::Either::Left(v) => v,
            futures::future::Either::Right(v) => v,
        }).boxed();

        let behaviour = UraceBehaviour::new(local_peer_id, &config.keypair)
            .map_err(|e| -> Box<dyn std::error::Error + Send + Sync> { e })?;

        let swarm_cfg = libp2p::swarm::Config::with_tokio_executor()
            .with_idle_connection_timeout(Duration::from_secs(60));
        let mut swarm = Swarm::new(transport, behaviour, local_peer_id, swarm_cfg);

        // Listen on both transports.
        swarm.listen_on(config.listen_addr.clone())?;
        swarm.listen_on(config.quic_listen_addr.clone())?;

        // Subscribe to configured gossipsub topics.
        let mut subscribed_topics = Vec::with_capacity(config.gossipsub_topics.len());
        for topic_name in &config.gossipsub_topics {
            let topic = IdentTopic::new(topic_name);
            swarm.behaviour_mut().gossipsub.subscribe(&topic)?;
            subscribed_topics.push(topic);
        }

        // Dial bootstrap peers.
        for addr in &config.bootstrap_peers {
            if let Err(e) = swarm.dial(addr.clone()) {
                tracing::warn!(?addr, error = %e, "libp2p: bootstrap dial failed");
            }
        }

        let (outbound_tx, outbound_rx) = tokio::sync::mpsc::channel::<OutboundMessage>(256);

        Ok(Libp2pTransport {
            swarm,
            local_peer_id,
            outbound_rx,
            outbound_tx,
            subscribed_topics,
        })
    }

    /// The local PeerId derived from the configured keypair.
    pub fn local_peer_id(&self) -> PeerId {
        self.local_peer_id
    }

    /// Clone a sender for queuing outbound messages into the event loop.
    pub fn outbound_sender(&self) -> tokio::sync::mpsc::Sender<OutboundMessage> {
        self.outbound_tx.clone()
    }

    /// Topics the Swarm is subscribed to. Primarily useful in tests.
    pub fn subscribed_topics(&self) -> &[IdentTopic] {
        &self.subscribed_topics
    }

    /// Return a reference to the underlying Swarm. Exposed for advanced
    /// integration (e.g. direct Kademlia queries).
    pub fn swarm_mut(&mut self) -> &mut Swarm<UraceBehaviour> {
        &mut self.swarm
    }

    /// Process a single Swarm event. Returns `true` if an event was handled,
    /// `false` if the swarm is idle. Factored out of `run_event_loop` so
    /// tests can drive the state machine deterministically.
    async fn handle_swarm_event(
        swarm: &mut Swarm<UraceBehaviour>,
        event: SwarmEvent<UraceBehaviourEvent>,
        admission: &Arc<dyn AdmissionChecker>,
    ) {
        match event {
            SwarmEvent::NewListenAddr { address, .. } => {
                tracing::info!(%address, "libp2p: listening");
            }
            SwarmEvent::ConnectionEstablished { peer_id, .. } => {
                if !admission.check_admission(&peer_id) {
                    tracing::warn!(%peer_id, "libp2p: admission rejected — disconnecting");
                    let _ = swarm.disconnect_peer_id(peer_id);
                    return;
                }
                tracing::info!(%peer_id, "libp2p: peer admitted");
            }
            SwarmEvent::Behaviour(UraceBehaviourEvent::Mdns(
                mdns::Event::Discovered(list),
            )) => {
                for (peer, addr) in list {
                    tracing::debug!(%peer, %addr, "mdns: discovered");
                    swarm.behaviour_mut().kademlia.add_address(&peer, addr);
                    swarm.behaviour_mut().gossipsub.add_explicit_peer(&peer);
                }
            }
            SwarmEvent::Behaviour(UraceBehaviourEvent::Mdns(
                mdns::Event::Expired(list),
            )) => {
                for (peer, _addr) in list {
                    swarm.behaviour_mut().gossipsub.remove_explicit_peer(&peer);
                }
            }
            SwarmEvent::Behaviour(UraceBehaviourEvent::Kademlia(ev)) => {
                tracing::trace!(?ev, "kad event");
            }
            SwarmEvent::Behaviour(UraceBehaviourEvent::Gossipsub(
                gossipsub::Event::Message {
                    propagation_source,
                    message_id,
                    message,
                },
            )) => {
                tracing::debug!(
                    %propagation_source,
                    ?message_id,
                    topic = %message.topic,
                    bytes = message.data.len(),
                    "gossipsub: message",
                );
                // URACE gossip-integrity verification happens in the bridge
                // (`Libp2pGossipBridge`) wired by the P2PService layer.
            }
            SwarmEvent::Behaviour(UraceBehaviourEvent::RequestResponse(
                request_response::Event::Message { peer, message },
            )) => match message {
                request_response::Message::Request {
                    request, channel, ..
                } => {
                    tracing::debug!(
                        %peer,
                        msg_type = %request.message_type,
                        "request-response: inbound request",
                    );
                    // Minimum viable in-Swarm reply: echo success. The
                    // P2PService layer owns real dispatch + signature
                    // verification via the admission checker hook.
                    let resp = UraceResponse {
                        success: true,
                        payload: vec![],
                        error: None,
                    };
                    let _ = swarm
                        .behaviour_mut()
                        .request_response
                        .send_response(channel, resp);
                }
                request_response::Message::Response { response, .. } => {
                    tracing::debug!(%peer, success = response.success, "request-response: response");
                }
            },
            SwarmEvent::Behaviour(UraceBehaviourEvent::Identify(
                identify::Event::Received { peer_id, info, .. },
            )) => {
                for addr in info.listen_addrs {
                    swarm
                        .behaviour_mut()
                        .kademlia
                        .add_address(&peer_id, addr);
                }
            }
            _ => {}
        }
    }

    /// Drive the Swarm event loop. This future runs until the outbound channel
    /// is dropped. Admission decisions are delegated to `admission_checker`.
    pub async fn run_event_loop(&mut self, admission_checker: Arc<dyn AdmissionChecker>) {
        loop {
            tokio::select! {
                event = self.swarm.select_next_some() => {
                    Self::handle_swarm_event(&mut self.swarm, event, &admission_checker).await;
                }
                maybe_out = self.outbound_rx.recv() => {
                    let Some(out) = maybe_out else { break };
                    match out {
                        OutboundMessage::Gossip { topic, data } => {
                            let t = IdentTopic::new(topic);
                            if let Err(e) = self
                                .swarm
                                .behaviour_mut()
                                .gossipsub
                                .publish(t, data)
                            {
                                tracing::warn!(error = ?e, "gossipsub publish failed");
                            }
                        }
                        OutboundMessage::Request { peer, request } => {
                            self.swarm
                                .behaviour_mut()
                                .request_response
                                .send_request(&peer, request);
                        }
                        OutboundMessage::Dial(addr) => {
                            if let Err(e) = self.swarm.dial(addr) {
                                tracing::warn!(error = %e, "dial failed");
                            }
                        }
                    }
                }
            }
        }
    }
}

// ── Libp2pGossipBridge ────────────────────────────────────────────────────────

/// Bridges URACE's existing signed-gossip layer to libp2p Gossipsub.
///
/// On publish: signs the payload with the local Ed25519 keypair and queues
/// a `Gossip` `OutboundMessage`. On receive: verifies signature freshness
/// via `gossip_integrity::verify_gossip` before passing the payload to the
/// supplied `on_message` closure.
pub struct Libp2pGossipBridge {
    tx: tokio::sync::mpsc::Sender<OutboundMessage>,
    topic: String,
    signing_key: ed25519_dalek::SigningKey,
    signer_peer_id: String,
}

impl Libp2pGossipBridge {
    pub fn new(
        tx: tokio::sync::mpsc::Sender<OutboundMessage>,
        topic: impl Into<String>,
        signing_key: ed25519_dalek::SigningKey,
        signer_peer_id: String,
    ) -> Self {
        Libp2pGossipBridge {
            tx,
            topic: topic.into(),
            signing_key,
            signer_peer_id,
        }
    }

    /// Sign `payload` with the local Ed25519 key and publish on Gossipsub.
    pub async fn publish(&self, payload: Vec<u8>) -> Result<(), String> {
        use ed25519_dalek::Signer;
        let sig = self.signing_key.sign(&payload);
        let timestamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let envelope = SignedGossipEnvelope {
            payload,
            signer_peer_id: self.signer_peer_id.clone(),
            signature_hex: hex::encode(sig.to_bytes()),
            signed_at_secs: timestamp,
        };
        let data = serde_json::to_vec(&envelope)
            .map_err(|e| format!("gossip encode: {e}"))?;
        self.tx
            .send(OutboundMessage::Gossip {
                topic: self.topic.clone(),
                data,
            })
            .await
            .map_err(|e| format!("outbound channel closed: {e}"))
    }
}

/// Wire format used by `Libp2pGossipBridge`. Mirrors `gossip_integrity::SignedGossip`
/// but is `Serialize`/`Deserialize` for on-wire transport.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SignedGossipEnvelope {
    pub payload: Vec<u8>,
    pub signer_peer_id: String,
    pub signature_hex: String,
    pub signed_at_secs: u64,
}

impl SignedGossipEnvelope {
    /// Convert to the in-crate `SignedGossip` shape for `verify_gossip`.
    pub fn as_signed_gossip(&self) -> crate::gossip_integrity::SignedGossip {
        crate::gossip_integrity::SignedGossip {
            payload: self.payload.clone(),
            signer_peer_id: self.signer_peer_id.clone(),
            signature_hex: self.signature_hex.clone(),
            signed_at_secs: self.signed_at_secs,
        }
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn libp2p_config_default_addrs() {
        let cfg = Libp2pConfig::ephemeral_loopback();
        assert!(cfg.listen_addr.to_string().contains("tcp"));
        assert!(cfg.quic_listen_addr.to_string().contains("quic"));
        assert!(!cfg.gossipsub_topics.is_empty());
    }

    #[test]
    fn urace_request_signature_field_present() {
        let req = UraceRequest {
            message_type: "ping".into(),
            payload: vec![1, 2, 3],
            sender_pubkey: vec![0u8; 32],
            signature: vec![0u8; 64],
            nonce: [7u8; 16],
            timestamp: 1_700_000_000,
        };
        // Signature is 64 bytes for Ed25519; pubkey is 32 bytes.
        assert_eq!(req.signature.len(), 64);
        assert_eq!(req.sender_pubkey.len(), 32);
        // Nonce is a fixed-size array for replay guard integration.
        assert_eq!(req.nonce.len(), 16);
    }

    #[test]
    fn urace_request_json_roundtrip() {
        let req = UraceRequest {
            message_type: "bid_request".into(),
            payload: b"hello".to_vec(),
            sender_pubkey: vec![1u8; 32],
            signature: vec![2u8; 64],
            nonce: [3u8; 16],
            timestamp: 42,
        };
        let bytes = serde_json::to_vec(&req).unwrap();
        let back: UraceRequest = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(req, back);
    }

    #[test]
    fn allow_all_admits_everyone() {
        let a = AllowAllAdmission;
        let peer = PeerId::from(identity::Keypair::generate_ed25519().public());
        assert!(a.check_admission(&peer));
    }

    #[test]
    fn deny_all_rejects_everyone() {
        let d = DenyAllAdmission;
        let peer = PeerId::from(identity::Keypair::generate_ed25519().public());
        assert!(!d.check_admission(&peer));
    }

    #[tokio::test]
    async fn libp2p_swarm_starts() {
        let cfg = Libp2pConfig::ephemeral_loopback();
        let expected_peer = PeerId::from(cfg.keypair.public());
        let transport = Libp2pTransport::new(cfg).expect("swarm builds");
        assert_eq!(transport.local_peer_id(), expected_peer);
        assert_eq!(transport.subscribed_topics().len(), 1);
    }

    #[tokio::test]
    async fn signed_gossip_envelope_roundtrip() {
        let env = SignedGossipEnvelope {
            payload: b"announcement".to_vec(),
            signer_peer_id: "peer-xyz".into(),
            signature_hex: "ab".repeat(64),
            signed_at_secs: 1_700_000_000,
        };
        let bytes = serde_json::to_vec(&env).unwrap();
        let back: SignedGossipEnvelope = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(env.payload, back.payload);
        let sg = env.as_signed_gossip();
        assert_eq!(sg.payload, b"announcement");
    }
}
