//! Kademlia routing table — R-6, BEP 5 DHT compatible.
//!
//! 256-bucket routing table (SHA-256 node IDs), K=20, α=3.
//! Matches `kademlia.py` logic exactly for routing-table compatibility with
//! Python peers during the transition period.
//!
//! Network I/O is NOT in this module — the routing table is local-only.
//! Transport uses the existing peer_exchange RPC path (Python) or the
//! `mainline` crate DHT socket (Rust) during R-7.

use crate::net_utils::{subnet24_from_endpoint, Subnet24};
use crate::transport::{new_txid, KademliaMessage, UdpTransport, RPC_TIMEOUT_SECS};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, VecDeque};
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::time::{timeout, Duration};

pub const K_BUCKET_SIZE: usize = 20;
pub const ALPHA: usize = 3;
pub const NODE_ID_BITS: usize = 256;

/// M22: Subnet diversity — max peers per /24 IPv4 subnet per bucket = floor(K / D).
pub const SUBNET_DIVERSITY_D: usize = 4;

/// Phase 2: Minimum collateral (UCR base units) a node must have locked to be
/// admitted to the routing table when collateral enforcement is active.
pub const MIN_COLLATERAL_UCR: u128 = 1_000;

/// Target number of *directly connected* peers for a healthy home-PC node.
///
/// This is NOT a cap on the total network size. Kademlia routing is O(log N) —
/// a node with 50 direct peers can route to any node in a billion-node network
/// in ~30 hops.  Home PCs can sustain ~50 open UDP connections with minimal
/// CPU/bandwidth overhead.  The actual network can grow without bound.
pub const TARGET_PEER_COUNT: usize = 50;

/// Minimum fraction of routing table buckets that must be non-empty (70%).
pub const MIN_ROUTING_TABLE_FILL_FRACTION: f64 = 0.70;

/// Returns `true` iff `endpoint` is non-empty and contains a colon (host:port).
pub fn is_valid_endpoint(endpoint: &str) -> bool {
    !endpoint.is_empty() && endpoint.contains(':')
}

pub fn peer_id_to_node_id(peer_id: &str) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(peer_id.as_bytes());
    hasher.finalize().into()
}

pub fn xor_distance(a: &[u8; 32], b: &[u8; 32]) -> [u8; 32] {
    let mut out = [0u8; 32];
    for i in 0..32 {
        out[i] = a[i] ^ b[i];
    }
    out
}

pub fn bucket_index(own_id: &[u8; 32], other_id: &[u8; 32]) -> usize {
    let dist = xor_distance(own_id, other_id);
    // leading zero bits in dist = how close; bucket = (bit_length - 1) of dist, or 0.
    for (byte_idx, &byte) in dist.iter().enumerate() {
        if byte != 0 {
            let bit_pos = 7 - byte.leading_zeros() as usize;
            return byte_idx * 8 + bit_pos;
        }
    }
    0
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NodeInfo {
    pub peer_id: String,
    /// node_id serialised as hex string for JSON compatibility.
    #[serde(
        serialize_with = "serialize_node_id",
        deserialize_with = "deserialize_node_id"
    )]
    pub node_id: [u8; 32],
    pub endpoint: String,
    pub last_seen_secs: f64,
    /// UCR base units locked as sybil-resistance collateral.
    /// Zero means no collateral (nodes without collateral may be excluded
    /// by routing tables that enforce `MIN_COLLATERAL_UCR`).
    #[serde(default)]
    pub collateral_locked_ucr: u128,
    /// Advertised capability flags. `None` = unknown (treat as capable for backwards compatibility).
    #[serde(default)]
    pub capabilities: Option<crate::p2p_capabilities::PeerCapabilities>,
}

fn serialize_node_id<S>(node_id: &[u8; 32], s: S) -> Result<S::Ok, S::Error>
where
    S: serde::Serializer,
{
    s.serialize_str(&hex::encode(node_id))
}

fn deserialize_node_id<'de, D>(d: D) -> Result<[u8; 32], D::Error>
where
    D: serde::Deserializer<'de>,
{
    use serde::de::Error;
    let s = String::deserialize(d)?;
    let bytes = hex::decode(&s).map_err(D::Error::custom)?;
    bytes
        .try_into()
        .map_err(|_| D::Error::custom("expected 32 bytes"))
}

impl NodeInfo {
    pub fn new(peer_id: impl Into<String>, endpoint: impl Into<String>) -> Self {
        let peer_id = peer_id.into();
        let node_id = peer_id_to_node_id(&peer_id);
        let last_seen_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        NodeInfo {
            peer_id,
            node_id,
            endpoint: endpoint.into(),
            last_seen_secs,
            collateral_locked_ucr: 0,
            capabilities: None,
        }
    }

    /// Create a node with explicit collateral amount for routing tables that
    /// enforce `MIN_COLLATERAL_UCR`.
    pub fn with_collateral(
        peer_id: impl Into<String>,
        endpoint: impl Into<String>,
        collateral_locked_ucr: u128,
    ) -> Self {
        let mut n = Self::new(peer_id, endpoint);
        n.collateral_locked_ucr = collateral_locked_ucr;
        n
    }

    pub fn touch(&mut self) {
        self.last_seen_secs = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
    }
}

/// A single Kademlia k-bucket (up to K=20 nodes, LRU eviction).
/// M22: Tracks per-/24-subnet counts to enforce subnet diversity.
pub struct KBucket {
    nodes: VecDeque<NodeInfo>,
    k: usize,
    subnet_counts: HashMap<Subnet24, usize>,
}

impl KBucket {
    pub fn new(k: usize) -> Self {
        KBucket {
            nodes: VecDeque::with_capacity(k),
            k,
            subnet_counts: HashMap::new(),
        }
    }

    /// Add or refresh a node. New entries appended at tail (MRU).
    ///
    /// M22 subnet diversity: If the node's /24 subnet already has `floor(K / D)` peers
    /// in this bucket, the insert is silently skipped (no eviction). The refresh path
    /// (peer already present) applies the subnet check only when the endpoint changes
    /// to a different /24 — prevents eclipse via refresh bypass.
    pub fn add(&mut self, node: NodeInfo) {
        // Minimum 1 so small test buckets are not completely blocked.
        let max_per_subnet = (self.k / SUBNET_DIVERSITY_D).max(1);

        // Refresh path: if already present, remove-and-reinsert.
        if let Some(pos) = self.nodes.iter().position(|n| n.peer_id == node.peer_id) {
            let old_subnet = subnet24_from_endpoint(&self.nodes[pos].endpoint);
            let new_subnet = subnet24_from_endpoint(&node.endpoint);

            // If the endpoint migrated to a different subnet, enforce diversity on the
            // new subnet before accepting — prevents eclipse via endpoint rotation.
            if old_subnet != new_subnet {
                if let Some(ref ns) = new_subnet {
                    let current_count = *self.subnet_counts.get(ns).unwrap_or(&0);
                    if current_count >= max_per_subnet {
                        return; // new subnet is saturated; reject the endpoint change
                    }
                }
            }

            // Decrement the old subnet slot.
            if let Some(ref os) = old_subnet {
                let count = self.subnet_counts.entry(os.clone()).or_insert(0);
                if *count > 0 {
                    *count -= 1;
                }
            }
            self.nodes.remove(pos);
            // Re-add at tail with updated subnet count.
            if let Some(subnet) = new_subnet {
                *self.subnet_counts.entry(subnet).or_insert(0) += 1;
            }
            self.nodes.push_back(node);
            return;
        }

        // New peer: check subnet diversity constraint first.
        if let Some(subnet) = subnet24_from_endpoint(&node.endpoint) {
            let current_count = *self.subnet_counts.get(&subnet).unwrap_or(&0);
            if current_count >= max_per_subnet {
                // Skip insert — subnet is saturated.
                return;
            }
        }

        // Bucket full: evict LRU (head).
        if self.nodes.len() >= self.k {
            if let Some(evicted) = self.nodes.pop_front() {
                if let Some(evicted_subnet) = subnet24_from_endpoint(&evicted.endpoint) {
                    let count = self.subnet_counts.entry(evicted_subnet).or_insert(0);
                    if *count > 0 {
                        *count -= 1;
                    }
                }
            }
        }

        // Insert new node.
        if let Some(subnet) = subnet24_from_endpoint(&node.endpoint) {
            *self.subnet_counts.entry(subnet).or_insert(0) += 1;
        }
        self.nodes.push_back(node);
    }

    pub fn remove(&mut self, peer_id: &str) {
        if let Some(pos) = self.nodes.iter().position(|n| n.peer_id == peer_id) {
            let endpoint = self.nodes[pos].endpoint.clone();
            self.nodes.remove(pos);
            if let Some(subnet) = subnet24_from_endpoint(&endpoint) {
                let count = self.subnet_counts.entry(subnet).or_insert(0);
                if *count > 0 {
                    *count -= 1;
                }
            }
        }
    }

    pub fn nodes(&self) -> &VecDeque<NodeInfo> {
        &self.nodes
    }

    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    pub fn is_full(&self) -> bool {
        self.nodes.len() >= self.k
    }

    /// M22: Returns reference to the per-subnet peer counts.
    pub fn subnet_counts(&self) -> &HashMap<Subnet24, usize> {
        &self.subnet_counts
    }
}

/// 256-bucket Kademlia routing table.
pub struct KademliaTable {
    own_id: [u8; 32],
    buckets: Vec<KBucket>,
    /// Minimum collateral required to join this routing table.
    /// 0 = no enforcement (default, maintains backward compatibility).
    min_collateral_ucr: u128,
    /// Endpoint → peer_id claim map. Rejects attempts by a different peer_id
    /// to register at an already-known endpoint (endpoint spoofing prevention).
    endpoint_to_peer: HashMap<String, String>,
    /// In-memory DHT value store: key → value (best-effort, not persisted).
    dht_store: HashMap<String, String>,
}

impl KademliaTable {
    pub fn new(own_peer_id: &str) -> Self {
        Self::with_min_collateral(own_peer_id, MIN_COLLATERAL_UCR)
    }

    /// Create a routing table that enforces a minimum collateral per node.
    pub fn with_min_collateral(own_peer_id: &str, min_collateral_ucr: u128) -> Self {
        let own_id = peer_id_to_node_id(own_peer_id);
        let buckets = (0..NODE_ID_BITS)
            .map(|_| KBucket::new(K_BUCKET_SIZE))
            .collect();
        KademliaTable {
            own_id,
            buckets,
            min_collateral_ucr,
            endpoint_to_peer: HashMap::new(),
            dht_store: HashMap::new(),
        }
    }

    /// Total number of nodes across all k-buckets.
    pub fn node_count(&self) -> usize {
        self.buckets.iter().map(|b| b.len()).sum()
    }

    pub fn add(&mut self, node: NodeInfo) {
        if node.node_id == self.own_id {
            return; // never add self
        }
        // Reject under-collateralized nodes when enforcement is active.
        if node.collateral_locked_ucr < self.min_collateral_ucr {
            return;
        }
        // Input validation: reject empty peer_id, oversized peer_id, or malformed endpoint.
        if node.peer_id.is_empty() || node.peer_id.len() > 128 || !is_valid_endpoint(&node.endpoint)
        {
            return;
        }
        // Endpoint claim check: reject if a different peer_id already owns this endpoint.
        if let Some(existing) = self.endpoint_to_peer.get(&node.endpoint) {
            if *existing != node.peer_id {
                tracing::debug!(
                    endpoint = %node.endpoint,
                    claimed_by = %existing,
                    new_peer = %node.peer_id,
                    "endpoint claim conflict — peer_id mismatch; rejected"
                );
                return;
            }
        }
        self.endpoint_to_peer
            .insert(node.endpoint.clone(), node.peer_id.clone());
        let idx = bucket_index(&self.own_id, &node.node_id);
        self.buckets[idx].add(node);
    }

    pub fn remove(&mut self, peer_id: &str) {
        let node_id = peer_id_to_node_id(peer_id);
        let idx = bucket_index(&self.own_id, &node_id);
        // Find endpoint before removal for cleanup.
        let endpoint = self.buckets[idx]
            .nodes()
            .iter()
            .find(|n| n.peer_id == peer_id)
            .map(|n| n.endpoint.clone());
        self.buckets[idx].remove(peer_id);
        if let Some(ep) = endpoint {
            self.endpoint_to_peer.remove(&ep);
        }
    }

    /// Find the `k` closest nodes to `target_id` by XOR distance.
    pub fn closest(&self, target_id: &[u8; 32], k: usize) -> Vec<&NodeInfo> {
        let mut all: Vec<&NodeInfo> = self.buckets.iter().flat_map(|b| b.nodes().iter()).collect();
        all.sort_by_key(|n| xor_distance(&n.node_id, target_id));
        all.into_iter().take(k).collect()
    }

    /// Find the `k` closest nodes that satisfy `cap_filter`.
    ///
    /// Nodes with `capabilities = None` are included (unknown = assumed capable for
    /// backwards compatibility with pre-Sprint-78 peers).
    pub fn closest_with_capability<F>(
        &self,
        target_id: &[u8; 32],
        k: usize,
        cap_filter: F,
    ) -> Vec<&NodeInfo>
    where
        F: Fn(&crate::p2p_capabilities::PeerCapabilities) -> bool,
    {
        let mut all: Vec<&NodeInfo> = self
            .buckets
            .iter()
            .flat_map(|b| b.nodes().iter())
            .filter(|n| n.capabilities.as_ref().map_or(true, &cap_filter))
            .collect();
        all.sort_by_key(|n| xor_distance(&n.node_id, target_id));
        all.into_iter().take(k).collect()
    }

    pub fn total_nodes(&self) -> usize {
        self.buckets.iter().map(|b| b.len()).sum()
    }

    /// M24 — Eclipse-resistant diverse peer selection.
    ///
    /// Returns up to `k` peers drawn from at most `max_buckets` different k-buckets.
    /// By spreading selection across buckets, this prevents an adversary controlling a
    /// single XOR-distance region from eclipsing the node's view.
    ///
    /// At most `ceil(k / max_buckets)` peers are drawn from each contributing bucket.
    pub fn diverse_closest(
        &self,
        target_id: &[u8; 32],
        k: usize,
        max_buckets: usize,
    ) -> Vec<&NodeInfo> {
        let max_b = max_buckets.max(1);
        let per_bucket = k.div_ceil(max_b);

        // Collect all nodes sorted by XOR distance.
        let mut all: Vec<&NodeInfo> = self.buckets.iter().flat_map(|b| b.nodes().iter()).collect();
        all.sort_by_key(|n| xor_distance(&n.node_id, target_id));

        let mut result: Vec<&NodeInfo> = Vec::with_capacity(k);
        let mut bucket_seen: std::collections::HashMap<usize, usize> =
            std::collections::HashMap::new();

        for node in all {
            if result.len() >= k {
                break;
            }
            let bidx = bucket_index(&self.own_id, &node.node_id);
            let count = bucket_seen.entry(bidx).or_insert(0);
            if *count < per_bucket {
                *count += 1;
                result.push(node);
            }
        }
        result
    }

    /// Send a PING to `peer` via `transport` and wait up to `RPC_TIMEOUT_SECS` for a PONG.
    ///
    /// Returns `Ok(true)` if the peer responded, `Ok(false)` on timeout, and `Err` only
    /// on a local I/O or encode failure (not on peer non-response).
    pub async fn ping_peer(
        &self,
        peer: &NodeInfo,
        transport: &UdpTransport,
    ) -> Result<bool, crate::transport::TransportError> {
        let txid = new_txid();
        let own_id = hex::encode(self.own_id);
        let ping = KademliaMessage::Ping {
            node_id: own_id,
            transaction_id: txid.clone(),
        };
        transport.send(&peer.endpoint, &ping).await?;

        let (mut rx, _handle) = transport.spawn_receive_loop();
        let result = timeout(Duration::from_secs(RPC_TIMEOUT_SECS), async {
            loop {
                match rx.recv().await {
                    Some(inbound) => {
                        if let KademliaMessage::Pong { transaction_id, .. } = &inbound.message {
                            if *transaction_id == txid {
                                return true;
                            }
                        }
                    }
                    None => return false,
                }
            }
        })
        .await;

        Ok(result.unwrap_or(false))
    }

    /// Perform a Kademlia FIND_NODE lookup for `target_id`.
    ///
    /// Sends `FindNode` to the `alpha` closest known peers and collects
    /// `FindNodeResponse` messages within `RPC_TIMEOUT_SECS`.
    /// Returns the union of all received peer contacts, deduplicated.
    pub async fn find_node(
        &self,
        target_id: &[u8; 32],
        transport: &UdpTransport,
    ) -> Result<Vec<NodeInfo>, crate::transport::TransportError> {
        let txid = new_txid();
        let own_id = hex::encode(self.own_id);
        let target_hex = hex::encode(target_id);

        let candidates = self.closest(target_id, ALPHA);
        if candidates.is_empty() {
            return Ok(vec![]);
        }

        let msg = KademliaMessage::FindNode {
            node_id: own_id,
            target_id: target_hex,
            transaction_id: txid.clone(),
        };

        for peer in &candidates {
            if let Err(e) = transport.send(&peer.endpoint, &msg).await {
                tracing::debug!("find_node: send to {} failed: {e}", peer.endpoint);
            }
        }

        let (mut rx, _handle) = transport.spawn_receive_loop();
        let expected = candidates.len();
        let mut collected: Vec<NodeInfo> = Vec::new();
        let mut seen_ids: std::collections::HashSet<String> = std::collections::HashSet::new();

        let _ = timeout(Duration::from_secs(RPC_TIMEOUT_SECS), async {
            let mut responses = 0usize;
            while responses < expected {
                match rx.recv().await {
                    Some(inbound) => {
                        if let KademliaMessage::FindNodeResponse {
                            transaction_id,
                            nodes,
                            ..
                        } = inbound.message
                        {
                            if transaction_id == txid {
                                responses += 1;
                                for contact in nodes {
                                    if seen_ids.insert(contact.node_id.clone()) {
                                        // Parse endpoint and reconstruct NodeInfo.
                                        let info = NodeInfo::new(contact.node_id, contact.addr);
                                        collected.push(info);
                                    }
                                }
                            }
                        }
                    }
                    None => break,
                }
            }
        })
        .await;

        Ok(collected)
    }

    /// Store a value in the local DHT under `key` (in-memory only, best-effort).
    pub fn store(&mut self, key: &str, value: &str) {
        self.dht_store.insert(key.to_owned(), value.to_owned());
    }

    /// Retrieve a previously stored DHT value for `key`; `None` if not found.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.dht_store.get(key).map(|s| s.as_str())
    }

    /// Export all known peers in the routing table as a JSON-serializable list.
    ///
    /// Each entry has `peer_id` (string), `address` (string), and `last_seen` (f64).
    pub fn export_routing_table(&self) -> Vec<serde_json::Value> {
        self.buckets
            .iter()
            .flat_map(|b| b.nodes().iter())
            .map(|n| {
                serde_json::json!({
                    "peer_id": n.peer_id,
                    "address": n.endpoint,
                    "last_seen": n.last_seen_secs,
                    "collateral_locked_ucr": n.collateral_locked_ucr.to_string(),
                })
            })
            .collect()
    }

    /// Import peers from a previously exported routing table JSON list.
    ///
    /// Malformed entries are silently skipped.
    pub fn import_routing_table(&mut self, peers: Vec<serde_json::Value>) {
        for entry in peers {
            let peer_id = match entry.get("peer_id").and_then(|v| v.as_str()) {
                Some(s) => s.to_owned(),
                None => continue,
            };
            let address = match entry.get("address").and_then(|v| v.as_str()) {
                Some(s) => s.to_owned(),
                None => continue,
            };
            let last_seen = entry
                .get("last_seen")
                .and_then(|v| v.as_f64())
                .unwrap_or(0.0);
            let collateral: u128 = entry
                .get("collateral_locked_ucr")
                .and_then(|v| v.as_str())
                .and_then(|s| s.parse().ok())
                .unwrap_or(0);
            let mut node = NodeInfo::with_collateral(&peer_id, &address, collateral);
            node.last_seen_secs = last_seen;
            self.add(node);
        }
    }

    /// Return all DHT store entries whose key starts with `prefix`.
    pub fn entries_with_prefix(&self, prefix: &str) -> Vec<(String, String)> {
        self.dht_store
            .iter()
            .filter(|(k, _)| k.starts_with(prefix))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    }

    /// M22: Returns the ratio of unique /24 subnets to total peers across all buckets.
    /// Returns 0.0 if the table is empty.
    pub fn subnet_diversity_ratio(&self) -> f64 {
        let total = self.total_nodes();
        if total == 0 {
            return 0.0;
        }
        // Merge subnet counts from all buckets.
        let mut merged: HashMap<Subnet24, usize> = HashMap::new();
        for bucket in &self.buckets {
            for (subnet, &count) in bucket.subnet_counts() {
                *merged.entry(subnet.clone()).or_insert(0) += count;
            }
        }
        let unique_subnets = merged.values().filter(|&&c| c > 0).count();
        unique_subnets as f64 / total as f64
    }
}

/// Tracks per-bucket refresh state to detect and remediate eclipse attacks.
///
/// A bucket is "stale" when no new node has been observed in it for
/// `refresh_interval_secs`. Stale buckets should trigger a FIND_NODE lookup
/// for a random ID in that bucket's range.
pub struct BucketRefreshScheduler {
    /// bucket_idx -> last_refresh_unix_secs
    last_refresh: HashMap<usize, u64>,
    refresh_interval_secs: u64,
}

impl BucketRefreshScheduler {
    /// Create a new scheduler with the given refresh interval.
    ///
    /// A refresh interval of 600 seconds (10 minutes) is recommended.
    pub fn new(refresh_interval_secs: u64) -> Self {
        BucketRefreshScheduler {
            last_refresh: HashMap::new(),
            refresh_interval_secs,
        }
    }

    /// Returns `true` if `bucket_idx` has not been refreshed within the interval.
    pub fn needs_refresh(&self, bucket_idx: usize, now_secs: u64) -> bool {
        match self.last_refresh.get(&bucket_idx) {
            None => true, // never refreshed
            Some(&last) => now_secs.saturating_sub(last) >= self.refresh_interval_secs,
        }
    }

    /// Mark `bucket_idx` as refreshed at `now_secs`.
    pub fn mark_refreshed(&mut self, bucket_idx: usize, now_secs: u64) {
        self.last_refresh.insert(bucket_idx, now_secs);
    }

    /// Return bucket indices in `table` that are non-empty and stale.
    ///
    /// These are the candidates for FIND_NODE refresh lookups.
    pub fn stale_buckets(&self, table: &KademliaTable, now_secs: u64) -> Vec<usize> {
        table
            .buckets
            .iter()
            .enumerate()
            .filter_map(|(idx, bucket)| {
                if !bucket.is_empty() && self.needs_refresh(idx, now_secs) {
                    Some(idx)
                } else {
                    None
                }
            })
            .collect()
    }
}

/// Phase 2: Per-peer collateral record — sybil-resistance lock backed by the ledger.
///
/// A node must lock `MIN_COLLATERAL_UCR` before being admitted to routing tables
/// that enforce `with_min_collateral`. Slashing deducts from this amount.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PeerCollateral {
    pub peer_id: String,
    /// Total UCR base units currently locked.
    pub locked_ucr: u128,
    /// Epoch at which the lock was created.
    pub locked_at_epoch: u64,
}

impl PeerCollateral {
    pub fn new(peer_id: impl Into<String>, locked_ucr: u128, locked_at_epoch: u64) -> Self {
        PeerCollateral {
            peer_id: peer_id.into(),
            locked_ucr,
            locked_at_epoch,
        }
    }

    /// Amount available for release (full balance; slashing reduces `locked_ucr` before calling).
    pub fn releasable_amount(&self) -> u128 {
        self.locked_ucr
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn add_and_find_closest() {
        let mut table = KademliaTable::new("self-peer");
        for i in 0..10u32 {
            table.add(NodeInfo::with_collateral(
                format!("peer-{i}"),
                format!("127.0.0.1:1000{i}"),
                MIN_COLLATERAL_UCR,
            ));
        }
        assert_eq!(table.total_nodes(), 10);
        let target = peer_id_to_node_id("peer-5");
        let closest = table.closest(&target, 3);
        assert_eq!(closest.len(), 3);
        // The first result should be peer-5 itself (distance 0).
        assert_eq!(closest[0].peer_id, "peer-5");
    }

    #[test]
    fn bucket_lru_eviction() {
        // K=3, D=4 → max_per_subnet = max(0, 1) = 1.
        // Use four distinct /24 subnets so subnet diversity does not interfere.
        let mut bucket = KBucket::new(3);
        let endpoints = ["1.0.0.1:0", "2.0.0.1:0", "3.0.0.1:0", "4.0.0.1:0"];
        for (i, ep) in endpoints.iter().enumerate() {
            bucket.add(NodeInfo::new(format!("p{i}"), *ep));
        }
        assert_eq!(bucket.len(), 3);
        // LRU (p0) was evicted.
        assert!(!bucket.nodes().iter().any(|n| n.peer_id == "p0"));
    }

    #[test]
    fn self_not_added() {
        let mut table = KademliaTable::new("self-peer");
        table.add(NodeInfo::with_collateral(
            "self-peer",
            "127.0.0.1:0",
            MIN_COLLATERAL_UCR,
        ));
        assert_eq!(table.total_nodes(), 0);
    }

    // ── M22 subnet diversity tests ────────────────────────────────────────────

    #[test]
    fn subnet_diversity_reject_sixth() {
        // K=20, D=4 → max 5 per /24 subnet. Sixth from same /24 must be skipped.
        let mut bucket = KBucket::new(20);
        for i in 0..5u8 {
            bucket.add(NodeInfo::new(
                format!("peer-{i}"),
                format!("1.2.3.{}:9000", i + 1),
            ));
        }
        assert_eq!(bucket.len(), 5, "first 5 from same /24 accepted");
        // Sixth peer from same /24 (1.2.3.x) must be silently skipped.
        bucket.add(NodeInfo::new("peer-5", "1.2.3.6:9000"));
        assert_eq!(bucket.len(), 5, "sixth from same /24 must be rejected");
    }

    #[test]
    fn subnet_diversity_allow_different_subnets() {
        let mut bucket = KBucket::new(20);
        let subnets = ["1.2.3", "10.0.0", "172.16.1", "192.168.0", "8.8.0"];
        for (i, s) in subnets.iter().enumerate() {
            bucket.add(NodeInfo::new(
                format!("peer-{i}"),
                format!("{s}.{}:9000", i + 1),
            ));
        }
        assert_eq!(
            bucket.len(),
            5,
            "one peer per distinct /24 should all be accepted"
        );
    }

    // M24 — eclipse-resistant diverse selection test

    #[test]
    fn diverse_closest_spreads_across_buckets() {
        let mut table = KademliaTable::new("self-peer");
        // Add 20 peers with distinct peer IDs.
        for i in 0..20u32 {
            table.add(NodeInfo::with_collateral(
                format!("peer-diverse-{i}"),
                format!("{}.0.0.1:9000", i + 1),
                MIN_COLLATERAL_UCR,
            ));
        }
        let target = peer_id_to_node_id("peer-diverse-5");
        // With max_buckets=4, k=8, at most ceil(8/4)=2 per bucket.
        let diverse = table.diverse_closest(&target, 8, 4);
        assert_eq!(diverse.len(), 8.min(table.total_nodes()));
    }

    #[test]
    fn subnet_diversity_refresh_allowed() {
        let mut bucket = KBucket::new(20);
        bucket.add(NodeInfo::new("peer-refresh", "1.2.3.4:9000"));
        assert_eq!(bucket.len(), 1);
        // Re-inserting same peer with same endpoint is a refresh — should not be blocked.
        bucket.add(NodeInfo::new("peer-refresh", "1.2.3.4:9000"));
        assert_eq!(bucket.len(), 1, "refresh must keep bucket len at 1");
    }

    #[test]
    fn subnet_diversity_refresh_blocked_when_new_subnet_saturated() {
        // Fill the 2.3.4.x subnet to max_per_subnet (K=20, D=4 → max=5).
        let mut bucket = KBucket::new(20);
        for i in 0..5u8 {
            bucket.add(NodeInfo::new(
                format!("peer-{i}"),
                format!("2.3.4.{}:9000", i + 1),
            ));
        }
        assert_eq!(bucket.len(), 5);

        // A peer with an existing slot in a different subnet tries to migrate to 2.3.4.x.
        bucket.add(NodeInfo::new("peer-migrant", "9.9.9.1:9000"));
        assert_eq!(bucket.len(), 6);

        // Attempt refresh with new endpoint in saturated 2.3.4.x subnet — must be rejected.
        bucket.add(NodeInfo::new("peer-migrant", "2.3.4.100:9000"));
        // peer-migrant must stay at its original endpoint (9.9.9.x subnet).
        let migrant = bucket.nodes().iter().find(|n| n.peer_id == "peer-migrant");
        assert!(migrant.is_some(), "peer-migrant must still be in bucket");
        assert_eq!(
            migrant.unwrap().endpoint,
            "9.9.9.1:9000",
            "endpoint must not change to saturated subnet"
        );
    }

    #[test]
    fn oversized_peer_id_rejected() {
        let mut table = KademliaTable::new("self");
        let long_id = "a".repeat(129);
        table.add(NodeInfo::with_collateral(
            long_id,
            "1.2.3.4:9000",
            MIN_COLLATERAL_UCR,
        ));
        assert_eq!(
            table.total_nodes(),
            0,
            "peer_id longer than 128 chars must be rejected"
        );
    }

    #[test]
    fn max_length_peer_id_accepted() {
        let mut table = KademliaTable::new("self");
        let exact_id = "b".repeat(128);
        table.add(NodeInfo::with_collateral(
            exact_id,
            "1.2.3.4:9000",
            MIN_COLLATERAL_UCR,
        ));
        assert_eq!(
            table.total_nodes(),
            1,
            "peer_id of exactly 128 chars must be accepted"
        );
    }

    // ── Phase 2: Collateral enforcement tests ────────────────────────────────

    #[test]
    fn collateral_enforcement_rejects_uncollateralized() {
        let mut table = KademliaTable::with_min_collateral("self", MIN_COLLATERAL_UCR);
        // No collateral → rejected.
        table.add(NodeInfo::new("peer-no-coll", "1.2.3.4:9000"));
        assert_eq!(
            table.total_nodes(),
            0,
            "node with 0 collateral must be rejected"
        );
    }

    #[test]
    fn collateral_enforcement_admits_collateralized() {
        let mut table = KademliaTable::with_min_collateral("self", MIN_COLLATERAL_UCR);
        let node = NodeInfo::with_collateral("peer-coll", "1.2.3.4:9000", MIN_COLLATERAL_UCR);
        table.add(node);
        assert_eq!(
            table.total_nodes(),
            1,
            "node meeting min collateral must be admitted"
        );
    }

    #[test]
    fn no_enforcement_admits_uncollateralized() {
        // A table created with min_collateral=0 admits nodes without collateral.
        let mut table = KademliaTable::with_min_collateral("self", 0);
        table.add(NodeInfo::new("peer-plain", "1.2.3.4:9000"));
        assert_eq!(table.total_nodes(), 1);
    }

    #[test]
    fn peer_collateral_releasable_amount() {
        let coll = PeerCollateral::new("peer-x", 5_000, 42);
        assert_eq!(coll.releasable_amount(), 5_000);
        assert_eq!(coll.locked_at_epoch, 42);
    }

    #[test]
    fn empty_peer_id_rejected() {
        let mut table = KademliaTable::new("self");
        table.add(NodeInfo::with_collateral(
            "",
            "1.2.3.4:9000",
            MIN_COLLATERAL_UCR,
        ));
        assert_eq!(table.total_nodes(), 0, "empty peer_id must be rejected");
    }

    #[test]
    fn endpoint_without_port_rejected() {
        let mut table = KademliaTable::new("self");
        table.add(NodeInfo::with_collateral(
            "peer-bad",
            "1.2.3.4",
            MIN_COLLATERAL_UCR,
        ));
        assert_eq!(
            table.total_nodes(),
            0,
            "endpoint without port must be rejected"
        );
    }

    #[test]
    fn endpoint_claim_conflict_rejected() {
        let mut table = KademliaTable::new("owner");
        // First peer claims endpoint.
        table.add(NodeInfo::with_collateral(
            "peer-a",
            "1.2.3.4:9000",
            MIN_COLLATERAL_UCR,
        ));
        // Second peer tries to claim same endpoint — rejected.
        table.add(NodeInfo::with_collateral(
            "peer-b",
            "1.2.3.4:9000",
            MIN_COLLATERAL_UCR,
        ));
        // Only peer-a should be in the table.
        assert_eq!(table.total_nodes(), 1);
        let nodes: Vec<_> = table
            .closest(&peer_id_to_node_id("peer-a"), 10)
            .into_iter()
            .collect();
        assert!(nodes.iter().any(|n| n.peer_id == "peer-a"));
        assert!(!nodes.iter().any(|n| n.peer_id == "peer-b"));
    }

    #[test]
    fn empty_endpoint_rejected() {
        let mut table = KademliaTable::new("self");
        table.add(NodeInfo::with_collateral(
            "peer-no-ep",
            "",
            MIN_COLLATERAL_UCR,
        ));
        assert_eq!(table.total_nodes(), 0, "empty endpoint must be rejected");
    }

    #[test]
    fn valid_endpoint_accepted() {
        let mut table = KademliaTable::new("self");
        table.add(NodeInfo::with_collateral(
            "peer-ok",
            "10.0.0.1:7000",
            MIN_COLLATERAL_UCR,
        ));
        assert_eq!(table.total_nodes(), 1);
    }

    #[test]
    fn export_import_round_trip() {
        let mut table = KademliaTable::with_min_collateral("self-peer", 0);
        for i in 0..5u32 {
            table.add(NodeInfo::new(
                format!("peer-export-{i}"),
                format!("{}.1.2.3:9000", i + 1),
            ));
        }
        let count_before = table.total_nodes();
        let exported = table.export_routing_table();
        assert_eq!(exported.len(), count_before);

        let mut table2 = KademliaTable::with_min_collateral("self-peer", 0);
        table2.import_routing_table(exported);
        assert_eq!(table2.total_nodes(), count_before);
    }
}
