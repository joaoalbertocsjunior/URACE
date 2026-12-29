//! Env-gated connectivity smoke test for a live bootstrap node.
//!
//! Run with:
//!   URACE_BOOTSTRAP_ADDR="peer_id@host:port" cargo test -p urace --test bootstrap_smoke -- --ignored

use urace_p2p::transport::{KademliaMessage, UdpTransport};

/// Send a Kademlia PING to the address in `URACE_BOOTSTRAP_ADDR` and expect
/// any UDP response within 2 seconds. Skips gracefully when env var is absent.
#[tokio::test]
#[ignore]
async fn bootstrap_connectivity() {
    let addr = match std::env::var("URACE_BOOTSTRAP_ADDR") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => {
            eprintln!("bootstrap_connectivity: URACE_BOOTSTRAP_ADDR not set — skipping");
            return;
        }
    };

    // Parse "peer_id@host:port" — take the addr part after '@'.
    let target_addr = match addr.split_once('@') {
        Some((_, a)) => a.to_owned(),
        None => addr.clone(),
    };
    let peer_id = addr.split_once('@').map(|(id, _)| id).unwrap_or("probe");

    let transport = UdpTransport::bind("0.0.0.0:0")
        .await
        .expect("failed to bind probe socket");

    let txid = format!(
        "probe-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );

    let ping = KademliaMessage::Ping {
        node_id: "bootstrap-probe".to_owned(),
        transaction_id: txid.clone(),
    };

    transport
        .send(&target_addr, &ping)
        .await
        .unwrap_or_else(|e| panic!("PING send to {target_addr} failed: {e}"));

    // Spawn receive loop and wait up to 2s for any response.
    let (mut rx, _handle) = transport.spawn_receive_loop();
    let response = tokio::time::timeout(std::time::Duration::from_secs(2), rx.recv()).await;

    match response {
        Ok(Some(msg)) => {
            eprintln!(
                "bootstrap_connectivity: received response from {peer_id}: {:?}",
                msg.message
            );
        }
        Ok(None) => {
            panic!("bootstrap_connectivity: channel closed before response from {target_addr}")
        }
        Err(_) => panic!(
            "bootstrap_connectivity: no response from bootstrap node at {target_addr} within 2s — \
             check that the node is running and the port is open"
        ),
    }
}
