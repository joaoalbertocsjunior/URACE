//! Sell-side RPC pricing tests.

use urace_cost::DirectCallBaseline;
use urace_p2p::peer_task_router::TaskBidRequest;
use urace_work::work_market_rpc::SellSideRpc;

#[test]
fn sell_side_rpc_pricing() {
    let rpc = SellSideRpc::new(0.5);
    let estimated_tokens: u64 = 1000;

    let bid_usd = rpc.compute_bid("planning", estimated_tokens);
    let direct =
        DirectCallBaseline::new().estimate_direct_cost("claude-sonnet-4-6", estimated_tokens, 0);

    assert!(bid_usd > 0.0, "bid must be positive");
    let expected = direct * 0.5;
    let diff = (bid_usd - expected).abs();
    assert!(
        diff < 1e-9,
        "bid must equal direct * 0.5; got {bid_usd}, expected {expected}"
    );
}

#[test]
fn sell_side_rpc_disabled() {
    let rpc = SellSideRpc::new(0.5);
    let req = TaskBidRequest {
        task_id: "task-1".to_string(),
        task_type: "planning".to_string(),
        estimated_tokens: 1000,
        required_capability: "subprocess".to_string(),
        transaction_id: "tx-1".to_string(),
    };

    let result = rpc.handle_bid_request(&req, "my-peer", false);
    assert!(result.is_none(), "disabled sell side must return None");
}

#[test]
fn sell_side_rpc_zero_tokens_returns_none() {
    let rpc = SellSideRpc::new(0.5);
    let req = TaskBidRequest {
        task_id: "task-2".to_string(),
        task_type: "planning".to_string(),
        estimated_tokens: 0,
        required_capability: "subprocess".to_string(),
        transaction_id: "tx-2".to_string(),
    };

    let result = rpc.handle_bid_request(&req, "my-peer", true);
    assert!(result.is_none(), "zero-token request must return None");
}

#[test]
fn sell_side_rpc_enabled_returns_bid() {
    let rpc = SellSideRpc::new(0.5);
    let req = TaskBidRequest {
        task_id: "task-3".to_string(),
        task_type: "implementation".to_string(),
        estimated_tokens: 2000,
        required_capability: "subprocess".to_string(),
        transaction_id: "tx-3".to_string(),
    };

    let bid = rpc
        .handle_bid_request(&req, "my-peer", true)
        .expect("must return bid");
    assert_eq!(bid.peer_id, "my-peer");
    assert_eq!(bid.task_id, "task-3");
    assert!(bid.bid_usd > 0.0);

    let direct = DirectCallBaseline::new().estimate_direct_cost("claude-sonnet-4-6", 2000, 0);
    assert!((bid.bid_usd - direct * 0.5).abs() < 1e-9);
}
