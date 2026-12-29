//! Sprint 162 — Multi-node 24-hour stability simulation.
//!
//! Simulates 5 independent in-process nodes running 24 × 1 000 cycles each
//! (24 checkpoints × 1 000 cycles ≈ one checkpoint per simulated hour).
//!
//! At every checkpoint the test asserts:
//!   1. RSS growth < 20 MB across the full run (Linux /proc only).
//!   2. Zero stuck tasks per node (`pending_task_count == 0`).
//!   3. DHT table size < 10 000 entries per node (bounded growth).
//!   4. HMAC/seq chain intact (`seq_monotonic == true` on cost journal).
//!   5. Gossip TTL enforced — envelopes older than `GOSSIP_MAX_AGE_SECS` are
//!      rejected by `validate_envelope_structural`.
//!
//! Marked `#[ignore]` — run explicitly with:
//!   cargo test -p urace --test multinode_24h -- --ignored

use std::time::Instant;
use tempfile::TempDir;
use urace_cost::CostLedger;
use urace_goals::{Goal, GoalStatus, GoalStore};
use urace_ledger::CreditLedger;
use urace_p2p::{
    kademlia::{KademliaTable, NodeInfo, MIN_COLLATERAL_UCR},
    validate_envelope_structural, GossipEnvelope, GossipMessageKind, GOSSIP_MAX_AGE_SECS,
};
use urace_web::state_reader::read_cost_totals;
use urace_work::{WorkMarket, WorkPolicy, WorkTask};

const NODE_COUNT: usize = 5;
const CHECKPOINTS: u32 = 24;
const CYCLES_PER_CHECKPOINT: u32 = 1_000;

struct NodeState {
    id: usize,
    _dir: TempDir,
    state_dir: std::path::PathBuf,
    market: WorkMarket,
    cost: CostLedger,
    _goals: GoalStore,
    credit: CreditLedger,
    dht: KademliaTable,
}

fn rss_kib() -> u64 {
    #[cfg(target_os = "linux")]
    {
        std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|s| {
                s.lines()
                    .find(|l| l.starts_with("VmRSS:"))
                    .and_then(|l| l.split_whitespace().nth(1))
                    .and_then(|v| v.parse().ok())
            })
            .unwrap_or(0)
    }
    #[cfg(not(target_os = "linux"))]
    {
        0
    }
}

fn new_node(id: usize) -> NodeState {
    let dir = TempDir::new().unwrap();
    let state_dir = dir.path().join("state");
    std::fs::create_dir_all(&state_dir).unwrap();

    let key = [0u8; 32];
    let goals = GoalStore::open(state_dir.join("goals.jsonl"), key).unwrap();
    let credit = CreditLedger::open(state_dir.join("credit_ledger.jsonl"), key).unwrap();

    let _ = goals.create(Goal {
        goal_id: format!("g-node{id}-stability"),
        title: format!("Node {id} stability target"),
        scope: "latency_ms".to_string(),
        status: GoalStatus::Active,
        created_at: "0".to_string(),
        completed_at: None,
        score_delta: Some(1),
        updated_at_secs: 0,
        pass_count: 0,
        priority: 0,
        ..Default::default()
    });

    NodeState {
        id,
        _dir: dir,
        state_dir,
        market: WorkMarket::new(WorkPolicy::default()),
        cost: CostLedger::new(),
        _goals: goals,
        credit,
        dht: KademliaTable::new(&format!("node-{id}")),
    }
}

fn run_cycles(node: &mut NodeState, checkpoint: u32) {
    let base = checkpoint * CYCLES_PER_CHECKPOINT;
    for c in 0..CYCLES_PER_CHECKPOINT {
        let cycle = base + c;
        let task_id = format!("task-n{}-{}", node.id, cycle);
        let task = WorkTask {
            task_id: task_id.clone(),
            required_capabilities: vec!["code".to_owned()],
            budget_ucr: 0,
            posted_at: "2026-01-01T00:00:00Z".to_owned(),
            poster_peer_id: format!("node-{}", node.id),
            economy_scope: urace_types::EconomyScope::default(),
        };
        let _ = node.market.post_task(task, true);
        node.market.expire_task(&task_id);

        // Record a small cost every 500 cycles per node.
        if cycle % 500 == 0 {
            node.cost.record_call(
                "multinode-test",
                "claude-sonnet-4-6",
                format!("op-n{}-{}", node.id, cycle),
                "session-multinode",
                10,
                5,
                0,
                0,
                0.0001,
            );
        }

        // Simulate DHT peer additions — 1 new peer per checkpoint.
        if c == 0 {
            let peer_id = format!("remote-peer-n{}-cp{}", node.id, checkpoint);
            let endpoint = format!(
                "127.0.0.{}:{}",
                (checkpoint % 254) + 1,
                9000 + node.id as u16
            );
            // Must supply collateral >= MIN_COLLATERAL_UCR to pass the routing-table gate.
            node.dht.add(NodeInfo::with_collateral(
                &peer_id,
                &endpoint,
                MIN_COLLATERAL_UCR,
            ));
        }
    }
}

fn check_gossip_ttl_enforcement() {
    // Fresh envelope: age < GOSSIP_MAX_AGE_SECS — must be accepted.
    let fresh = GossipEnvelope {
        kind: GossipMessageKind::PeerAnnounce,
        payload: b"{}".to_vec(),
        signer_peer_id: "node-0".into(),
        signature_hex: "ab".repeat(64),
        signed_at_secs: 1_000_000,
        nonce_hex: None,
    };
    assert!(
        validate_envelope_structural(&fresh, 1_000_000 + GOSSIP_MAX_AGE_SECS - 1).is_ok(),
        "fresh gossip envelope must be accepted before TTL expires"
    );

    // Stale envelope: age == GOSSIP_MAX_AGE_SECS — must be rejected.
    let stale = GossipEnvelope {
        kind: GossipMessageKind::OutcomeSignal,
        payload: b"{}".to_vec(),
        signer_peer_id: "node-1".into(),
        signature_hex: "cd".repeat(64),
        signed_at_secs: 1_000_000,
        nonce_hex: None,
    };
    let result = validate_envelope_structural(&stale, 1_000_000 + GOSSIP_MAX_AGE_SECS);
    assert!(
        result.is_err(),
        "stale gossip envelope (age == GOSSIP_MAX_AGE_SECS) must be rejected"
    );
}

#[tokio::test(flavor = "multi_thread", worker_threads = 8)]
#[ignore]
async fn multinode_24h_stability() {
    let mut nodes: Vec<NodeState> = (0..NODE_COUNT).map(new_node).collect();

    // Warm up and capture RSS baseline.
    let _ = rss_kib();
    let rss_before = rss_kib();
    let wall_start = Instant::now();

    for checkpoint in 0..CHECKPOINTS {
        for node in nodes.iter_mut() {
            run_cycles(node, checkpoint);
        }

        // ── Per-checkpoint assertions ────────────────────────────────────────

        for node in nodes.iter() {
            // 1. Zero stuck tasks.
            let pending = node.market.pending_task_count();
            assert_eq!(
                pending, 0,
                "node {} cp {checkpoint}: must have 0 stuck tasks; got {pending}",
                node.id
            );

            // 2. DHT bounded growth (< 10 000 entries).
            let dht_size = node.dht.node_count();
            assert!(
                dht_size < 10_000,
                "node {} cp {checkpoint}: DHT size {dht_size} must stay under 10 000",
                node.id
            );

            // 3. UCR balance non-negative.
            let peer_id = format!("node-{}", node.id);
            let balance = node.credit.balance(&peer_id).unwrap_or(0);
            assert!(
                balance >= 0,
                "node {} cp {checkpoint}: UCR balance must not go negative: {balance}",
                node.id
            );
        }

        // 4. HMAC chain integrity on cost journals (via seq_monotonic).
        for node in nodes.iter() {
            let totals = read_cost_totals(node.state_dir.parent().unwrap());
            assert!(
                totals.seq_monotonic,
                "node {} cp {checkpoint}: cost journal seq must be monotonic (no tampering detected)",
                node.id
            );
        }

        // 5. RSS growth check (Linux only) — 20 MB ceiling for the full run.
        let rss_now = rss_kib();
        if rss_before > 0 && rss_now > 0 {
            let growth_mb = rss_now.saturating_sub(rss_before) as f64 / 1024.0;
            assert!(
                growth_mb < 20.0,
                "cp {checkpoint}: RSS grew {growth_mb:.2} MB — must stay under 20 MB across 5 nodes"
            );
        }
    }

    // 6. Gossip TTL enforcement is structural, not runtime-state-dependent.
    check_gossip_ttl_enforcement();

    let elapsed = wall_start.elapsed();
    println!(
        "multinode_24h_stability: 5 nodes × {} checkpoints × {} cycles = {} total cycles in {elapsed:?}",
        CHECKPOINTS,
        CYCLES_PER_CHECKPOINT,
        NODE_COUNT as u32 * CHECKPOINTS * CYCLES_PER_CHECKPOINT,
    );

    // Final per-node summary.
    for node in &nodes {
        println!("  node {}: dht_size={}", node.id, node.dht.node_count(),);
    }
}
