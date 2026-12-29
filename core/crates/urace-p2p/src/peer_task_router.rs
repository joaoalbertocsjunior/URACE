//! Phase 2: PeerTaskRouter — broadcast bid requests to K closest peers,
//! collect bids within RPC_TIMEOUT_SECS, return the cheapest qualified bid.
//!
//! Falls back to a self-bid at `local_cost_usd` when no peers respond.
//!
//! # Message flow
//! 1. Router sends `KademliaMessage::TaskBidRequest` to K closest peers.
//! 2. Each peer that accepts replies with `KademliaMessage::TaskBidResponse`.
//! 3. After `RPC_TIMEOUT_SECS`, the cheapest accepted bid wins.
//! 4. If no bids arrive, the router returns a self-bid.

use crate::kademlia::{peer_id_to_node_id, KademliaTable, K_BUCKET_SIZE, MIN_COLLATERAL_UCR};
use crate::rate_limiter::{PeerRateLimiter, RateLimitResult};
use crate::replay_guard::{ReplayGuard, ReplayResult};
use crate::service_registry::ServiceRegistry;
use crate::sybil_registry::SybilRegistry;
use crate::transport::{new_txid, KademliaMessage, UdpTransport, RPC_TIMEOUT_SECS};
use dashmap::DashMap;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;
use urace_cost::DirectCallBaseline;

// ── Wire types ────────────────────────────────────────────────────────────────

/// Sent by the router to candidate peers to solicit a cost bid.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TaskBidRequest {
    pub task_id: String,
    pub task_type: String,
    pub estimated_tokens: u64,
    pub required_capability: String,
    pub transaction_id: String,
}

/// Returned by a peer that is willing and able to execute the task.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct TaskBid {
    pub peer_id: String,
    pub task_id: String,
    pub bid_usd: f64,
    /// "subprocess" or "cloud-llm"
    pub capability_attestation: String,
    pub transaction_id: String,
    /// UDP endpoint of the bidding peer (e.g. "127.0.0.1:7302").
    /// Populated from InboundMessage.from on the router side — never serialised.
    #[serde(skip)]
    pub peer_addr: String,
}

// ── Routing decision ─────────────────────────────────────────────────────────

/// Decision returned by `route_with_cost_check`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "decision", rename_all = "snake_case")]
pub enum RoutingDecision {
    /// Delegate execution to a remote peer.
    Borrow { peer: TaskBid },
    /// Execute locally — P2P borrowing is not cheaper.
    ExecuteLocally,
}

// ── PeerTaskRouter ────────────────────────────────────────────────────────────

pub struct PeerTaskRouter {
    transport: Arc<UdpTransport>,
    routing_table: Arc<RwLock<KademliaTable>>,
    local_peer_id: String,
    /// Per-requester rate limiter — prevents a single peer from flooding the router.
    rate_limiter: PeerRateLimiter,
    /// Optional service registry. When set, candidates are filtered to active services.
    pub service_registry: Option<ServiceRegistry>,
    /// Replay guard — prevents the same task_id from being routed twice within the window.
    replay_guard: Arc<Mutex<ReplayGuard>>,
    /// Optional sybil registry — when set, filters candidates to peers with MIN_COLLATERAL_UCR.
    sybil_registry: Option<Arc<SybilRegistry>>,
    /// Optional peer improvement loop — used to prefer higher-reputation peers at equal price.
    improvement_loop: Option<Arc<parking_lot::Mutex<crate::peer_improvement::ImprovementLoop>>>,
    /// Remote asset cache from gossip announcements: capability_tag → (feature_id, owner_peer_id).
    /// When set, peers cached here are injected as candidates before Kademlia lookup.
    remote_asset_cache: Option<Arc<DashMap<String, (String, String)>>>,
}

impl PeerTaskRouter {
    pub fn new(
        transport: Arc<UdpTransport>,
        routing_table: Arc<RwLock<KademliaTable>>,
        peer_id: &str,
    ) -> Self {
        PeerTaskRouter {
            transport,
            routing_table,
            local_peer_id: peer_id.to_owned(),
            rate_limiter: PeerRateLimiter::new(),
            service_registry: None,
            replay_guard: Arc::new(Mutex::new(ReplayGuard::new())),
            sybil_registry: None,
            improvement_loop: None,
            remote_asset_cache: None,
        }
    }

    /// Attach a service registry to filter candidates to active services.
    pub fn with_service_registry(mut self, registry: ServiceRegistry) -> Self {
        self.service_registry = Some(registry);
        self
    }

    /// Attach a sybil registry to enforce MIN_COLLATERAL_UCR at routing time.
    pub fn with_sybil_registry(mut self, registry: Arc<SybilRegistry>) -> Self {
        self.sybil_registry = Some(registry);
        self
    }

    /// Attach a peer improvement loop to prefer higher-reputation peers at equal bid price.
    pub fn with_improvement_loop(
        mut self,
        lp: Arc<parking_lot::Mutex<crate::peer_improvement::ImprovementLoop>>,
    ) -> Self {
        self.improvement_loop = Some(lp);
        self
    }

    /// Attach the gossip remote asset cache for capability-aware routing.
    pub fn with_remote_asset_cache(
        mut self,
        cache: Arc<DashMap<String, (String, String)>>,
    ) -> Self {
        self.remote_asset_cache = Some(cache);
        self
    }

    /// Broadcast a task bid request to the K closest peers, collect bids within
    /// `RPC_TIMEOUT_SECS`, and return the cheapest qualified bid.
    ///
    /// Falls back to a self-bid at `local_cost_usd` if no peers respond or if
    /// the requesting peer (identified by `task_id` prefix convention) is rate-limited.
    pub async fn route_task(
        &self,
        task_id: &str,
        task_type: &str,
        estimated_tokens: u64,
        local_cost_usd: f64,
    ) -> TaskBid {
        // Replay-guard check: reject routing the same task_id twice within the window.
        // This prevents replay attacks where a stale bid request is re-injected.
        let now_unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let replay_result = self
            .replay_guard
            .lock()
            .check_with_nonce(task_id, None, now_unix);
        if replay_result != ReplayResult::Fresh {
            tracing::debug!(
                task_id = %task_id,
                "route_task: replay detected, returning self-bid"
            );
            let txid = new_txid();
            return self.self_bid(task_id, local_cost_usd, &txid);
        }

        // Rate-limit check: each task_type has an independent token bucket.
        // When the bucket is exhausted, fall back to a self-bid immediately without
        // broadcasting to the network (prevents flooding under load).
        let txid = new_txid();
        if let RateLimitResult::RateLimited { .. } = self.rate_limiter.check(task_type) {
            tracing::debug!("route_task: rate-limited for task_type={task_type}, self-bid");
            return self.self_bid(task_id, local_cost_usd, &txid);
        }

        let bid_request = TaskBidRequest {
            task_id: task_id.to_owned(),
            task_type: task_type.to_owned(),
            estimated_tokens,
            required_capability: "subprocess".to_owned(),
            transaction_id: txid.clone(),
        };

        let request_value = match serde_json::to_value(&bid_request) {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("route_task: failed to serialise bid request: {e}");
                return self.self_bid(task_id, local_cost_usd, &txid);
            }
        };

        // DHT lookup: check if any peer has stored "feature:<task_type>" in the routing table.
        {
            let dht_key = format!("feature:{task_type}");
            let dht_hit = {
                let table = self.routing_table.read().await;
                table.get(&dht_key).map(|v| v.to_owned())
            };
            if let Some(value) = dht_hit {
                if let Ok(parsed) = serde_json::from_str::<serde_json::Value>(&value) {
                    let peer_id = parsed
                        .get("peer_id")
                        .and_then(|v| v.as_str())
                        .unwrap_or("")
                        .to_owned();
                    let endpoint_opt: Option<String> = {
                        let table = self.routing_table.read().await;
                        table
                            .closest(&peer_id_to_node_id(&peer_id), 1)
                            .into_iter()
                            .find(|n| n.peer_id == peer_id)
                            .map(|n| n.endpoint.clone())
                    };
                    if let Some(endpoint) = endpoint_opt {
                        tracing::debug!(
                            capability = %task_type,
                            peer = %peer_id,
                            "route_task: DHT hit — using stored feature entry"
                        );
                        let txid = new_txid();
                        return TaskBid {
                            peer_id,
                            peer_addr: endpoint,
                            task_id: task_id.to_owned(),
                            bid_usd: local_cost_usd * 0.5,
                            capability_attestation: "dht_lookup".to_owned(),
                            transaction_id: txid,
                        };
                    }
                }
            }
        }

        // If the remote asset cache has an entry for this task_type (capability), prefer
        // that peer by injecting it as the sole candidate without a Kademlia round-trip.
        if let Some(ref cache) = self.remote_asset_cache {
            if let Some(entry) = cache.get(task_type) {
                let (feature_id, owner_peer_id) = entry.value().clone();
                // Look up the owner's endpoint in the routing table.
                let endpoint_opt: Option<String> = {
                    let table = self.routing_table.read().await;
                    table
                        .closest(&peer_id_to_node_id(&owner_peer_id), 1)
                        .into_iter()
                        .find(|n| n.peer_id == owner_peer_id)
                        .map(|n| n.endpoint.clone())
                };
                if let Some(endpoint) = endpoint_opt {
                    tracing::debug!(
                        capability = %task_type,
                        feature_id = %feature_id,
                        peer = %owner_peer_id,
                        "route_task: gossip cache hit — using announced peer"
                    );
                    let txid = new_txid();
                    return TaskBid {
                        peer_id: owner_peer_id,
                        peer_addr: endpoint,
                        task_id: task_id.to_owned(),
                        bid_usd: local_cost_usd * 0.5,
                        capability_attestation: "gossip_cache".to_owned(),
                        transaction_id: txid,
                    };
                }
            }
        }

        // Find K closest peers by XOR distance to task_id.
        let target_node_id = peer_id_to_node_id(task_id);
        let all_candidates: Vec<(String, String)> = {
            let table = self.routing_table.read().await;
            table
                .closest(&target_node_id, K_BUCKET_SIZE)
                .into_iter()
                .map(|n| (n.peer_id.clone(), n.endpoint.clone()))
                .collect()
        };

        // Filter to active services when a registry is configured.
        let candidates: Vec<(String, String)> = if let Some(ref registry) = self.service_registry {
            all_candidates
                .into_iter()
                .filter(|(peer_id, _)| {
                    registry
                        .get(peer_id)
                        .map(|e| e.state.is_active())
                        .unwrap_or(true) // allow peers not yet in registry (new peers)
                })
                .collect()
        } else {
            all_candidates
        };

        // Filter by collateral — peers without minimum staked collateral are excluded.
        let candidates: Vec<(String, String)> = if let Some(ref sybil) = self.sybil_registry {
            candidates
                .into_iter()
                .filter(|(peer_id, _)| sybil.collateral_for(peer_id) >= MIN_COLLATERAL_UCR)
                .collect()
        } else {
            candidates
        };

        if candidates.is_empty() {
            tracing::debug!("route_task: no peers in routing table — self-bid");
            return self.self_bid(task_id, local_cost_usd, &txid);
        }

        // Send TaskBidRequest to each candidate.
        let bid_msg = KademliaMessage::TaskBidRequest {
            node_id: self.local_peer_id.clone(),
            task_id: task_id.to_owned(),
            value: request_value,
            transaction_id: txid.clone(),
        };

        for (_peer_id, endpoint) in &candidates {
            if let Err(e) = self.transport.send(endpoint, &bid_msg).await {
                tracing::debug!("route_task: send to {endpoint} failed: {e}");
            }
        }

        // Open receive loop and collect TaskBidResponse messages within timeout.
        let (mut rx, recv_handle) = self.transport.spawn_receive_loop();
        let deadline = Duration::from_secs(RPC_TIMEOUT_SECS);
        let mut bids: Vec<TaskBid> = Vec::new();
        let expected_responses = candidates.len();

        let collect = async {
            while bids.len() < expected_responses {
                match rx.recv().await {
                    Some(inbound) => {
                        let sender_addr = inbound.from.to_string();
                        if let KademliaMessage::TaskBidResponse {
                            transaction_id,
                            value: Some(bid_value),
                            ..
                        } = inbound.message
                        {
                            if transaction_id == txid {
                                match serde_json::from_value::<TaskBid>(bid_value) {
                                    Ok(mut bid) if bid.task_id == task_id => {
                                        bid.peer_addr = sender_addr;
                                        bids.push(bid);
                                    }
                                    Ok(_) => {}
                                    Err(e) => tracing::debug!("route_task: bad bid payload: {e}"),
                                }
                            }
                        }
                    }
                    None => break,
                }
            }
        };

        let _ = tokio::time::timeout(deadline, collect).await;
        recv_handle.abort();

        tracing::debug!(
            task_id = %task_id,
            bid_count = bids.len(),
            "bid market cleared"
        );

        // Sort by price (ascending), then by peer reputation (descending) as tiebreaker.
        let reputation = |peer_id: &str| -> f64 {
            self.improvement_loop
                .as_ref()
                .map(|lp| lp.lock().peer_quality_score(peer_id))
                .unwrap_or(0.0)
        };
        bids.sort_by(|a, b| {
            a.bid_usd
                .partial_cmp(&b.bid_usd)
                .unwrap_or(std::cmp::Ordering::Equal)
                .then_with(|| {
                    let qa = reputation(&a.peer_id);
                    let qb = reputation(&b.peer_id);
                    qb.partial_cmp(&qa).unwrap_or(std::cmp::Ordering::Equal)
                })
        });
        bids.into_iter()
            .next()
            .unwrap_or_else(|| self.self_bid(task_id, local_cost_usd, &txid))
    }

    /// Route a task with an explicit cost check against the direct-call baseline.
    ///
    /// Uses `DirectCallBaseline::cheaper_to_borrow` to decide whether the best P2P
    /// bid beats the local execution cost.  When it does, returns `Borrow { peer }`;
    /// when it does not (or no peers respond), returns `ExecuteLocally`.
    ///
    /// # Arguments
    /// * `task_id` — unique task identifier
    /// * `task_type` — task category (used for rate limiting)
    /// * `local_cost_usd` — cost to run locally (the reference baseline)
    /// * `model` — model name used to look up the direct-call price
    /// * `input_tokens` / `output_tokens` — token counts for the direct baseline calc
    pub async fn route_with_cost_check(
        &self,
        task_id: &str,
        task_type: &str,
        local_cost_usd: f64,
        model: &str,
        input_tokens: u64,
        output_tokens: u64,
    ) -> RoutingDecision {
        let baseline = DirectCallBaseline::new();
        let direct_usd = {
            let est = baseline.estimate_direct_cost(model, input_tokens, output_tokens);
            // Fall back to `local_cost_usd` if model is unknown (returns 0.0).
            if est > 0.0 {
                est
            } else {
                local_cost_usd
            }
        };

        // Collect the best P2P bid using the existing route_task path.
        let best_bid = self
            .route_task(
                task_id,
                task_type,
                input_tokens + output_tokens,
                local_cost_usd,
            )
            .await;

        // If the winning bid came from ourselves, there is nothing to borrow.
        let is_self_bid = best_bid.peer_id == self.local_peer_id;
        if is_self_bid {
            return RoutingDecision::ExecuteLocally;
        }

        market_clear(vec![best_bid], direct_usd, &self.local_peer_id)
    }

    fn self_bid(&self, task_id: &str, cost_usd: f64, txid: &str) -> TaskBid {
        TaskBid {
            peer_id: self.local_peer_id.clone(),
            peer_addr: String::new(), // self-bids are never dispatched via transport
            task_id: task_id.to_owned(),
            bid_usd: cost_usd,
            capability_attestation: "subprocess".to_owned(),
            transaction_id: txid.to_owned(),
        }
    }
}

// ── Market clearing ───────────────────────────────────────────────────────────

/// Select the winning bid from a collected set using the epsilon rule.
///
/// A bid qualifies only when `bid_usd < direct_usd * 0.99` (must be at least 1% cheaper).
/// Among qualifying bids the cheapest wins; ties are broken by existing sort order.
/// Returns `ExecuteLocally` when no bid qualifies or `bids` is empty.
pub fn market_clear(bids: Vec<TaskBid>, direct_usd: f64, local_peer_id: &str) -> RoutingDecision {
    const EPSILON: f64 = 0.99;
    let threshold = direct_usd * EPSILON;
    let winner = bids
        .into_iter()
        .filter(|b| b.peer_id != local_peer_id && b.bid_usd < threshold)
        .min_by(|a, b| {
            a.bid_usd
                .partial_cmp(&b.bid_usd)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
    match winner {
        Some(peer) => RoutingDecision::Borrow { peer },
        None => RoutingDecision::ExecuteLocally,
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kademlia::{NodeInfo, MIN_COLLATERAL_UCR};

    #[tokio::test]
    async fn self_bid_when_no_peers() {
        let transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
        let table = Arc::new(RwLock::new(KademliaTable::new("router-node")));
        let router = PeerTaskRouter::new(transport, table, "router-node");

        let bid = router.route_task("task-001", "lint", 100, 0.05).await;

        assert_eq!(bid.peer_id, "router-node");
        assert_eq!(bid.task_id, "task-001");
        assert!((bid.bid_usd - 0.05).abs() < 1e-10);
    }

    #[tokio::test]
    async fn bid_serialization_roundtrip() {
        let bid = TaskBid {
            peer_id: "peer-x".into(),
            peer_addr: "127.0.0.1:9000".into(),
            task_id: "task-42".into(),
            bid_usd: 0.123,
            capability_attestation: "cloud-llm".into(),
            transaction_id: "tx-abc".into(),
        };
        let serialized = serde_json::to_value(&bid).unwrap();
        let deserialized: TaskBid = serde_json::from_value(serialized).unwrap();
        assert_eq!(deserialized.peer_id, bid.peer_id);
        assert!((deserialized.bid_usd - bid.bid_usd).abs() < 1e-15);
        // peer_addr is #[serde(skip)] — not in wire format, default after deserialise
        assert_eq!(deserialized.peer_addr, "");
    }

    #[tokio::test]
    async fn route_task_with_unreachable_peers_falls_back_to_self() {
        let transport = Arc::new(UdpTransport::bind("127.0.0.1:0").await.unwrap());
        let table = Arc::new(RwLock::new(KademliaTable::new("router-node")));
        {
            let mut t = table.write().await;
            // Add a peer pointing at a port that won't respond.
            t.add(NodeInfo::with_collateral(
                "unreachable-peer",
                "127.0.0.1:19999",
                MIN_COLLATERAL_UCR,
            ));
        }
        let router = PeerTaskRouter::new(Arc::clone(&transport), table, "router-node");

        let bid = router
            .route_task("task-no-response", "build", 200, 0.10)
            .await;

        // Should fall back to self-bid since no peer responded within timeout.
        assert_eq!(bid.peer_id, "router-node");
        assert!((bid.bid_usd - 0.10).abs() < 1e-10);
    }
}
