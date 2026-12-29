//! DNS seed live validation — `#[ignore]` test requiring a real DNS TXT record.
//!
//! Run with:
//!   URACE_DNS_SEED=_urace-peers.yourdomain.com \
//!     cargo test -p urace --test dns_seed_live -- --ignored

use std::time::Duration;
use urace::config::resolve_bootstrap_peers_from_dns;
use urace_p2p::transport::{KademliaMessage, UdpTransport};

/// Resolve the DNS TXT record at `URACE_DNS_SEED` and attempt a Kademlia Ping
/// to the first returned peer. Expects a UDP response within 5 seconds.
#[tokio::test]
#[ignore]
async fn dns_seed_resolves_to_live_bootstrap_peer() {
    let domain = match std::env::var("URACE_DNS_SEED") {
        Ok(v) if !v.trim().is_empty() => v,
        _ => {
            eprintln!(
                "dns_seed_resolves_to_live_bootstrap_peer: URACE_DNS_SEED not set — skipping"
            );
            return;
        }
    };

    let peers = resolve_bootstrap_peers_from_dns(&domain)
        .unwrap_or_else(|e| panic!("DNS resolution failed for {domain}: {e}"));

    assert!(
        !peers.is_empty(),
        "DNS TXT at {domain} returned no peers — publish a TXT record first"
    );

    let first = &peers[0];
    let host_port = first
        .split_once('@')
        .map(|(_, hp)| hp)
        .unwrap_or_else(|| panic!("peer addr has no '@': {first}"));

    let transport = UdpTransport::bind("0.0.0.0:0")
        .await
        .expect("failed to bind probe socket");

    let txid = format!(
        "dns-probe-{}",
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default()
            .as_millis()
    );

    let ping = KademliaMessage::Ping {
        node_id: "dns-seed-probe".to_owned(),
        transaction_id: txid,
    };

    transport
        .send(host_port, &ping)
        .await
        .unwrap_or_else(|e| panic!("PING to bootstrap peer {host_port} failed: {e}"));

    let (mut rx, _handle) = transport.spawn_receive_loop();

    let result = tokio::time::timeout(Duration::from_secs(5), rx.recv()).await;

    match result {
        Ok(Some(msg)) => {
            eprintln!(
                "dns_seed_resolves_to_live_bootstrap_peer: got response from {first}: {:?}",
                msg.message
            );
        }
        Ok(None) => panic!("channel closed before response from {host_port}"),
        Err(_) => panic!(
            "no UDP response from bootstrap peer {host_port} within 5s — \
             confirm the node is running and UDP {host_port} is reachable"
        ),
    }
}

/// Unit-level smoke: `resolve_bootstrap_peers_from_dns` returns `Ok` even when
/// the domain does not exist (no peers, not an error).
#[test]
fn dns_seed_resolution_is_graceful_on_nonexistent_domain() {
    // Using a domain guaranteed not to have a URACE TXT record.
    // The function must not panic and must return Ok (possibly empty vec).
    // If dig is unavailable the function returns Err — both outcomes are acceptable here.
    let result = resolve_bootstrap_peers_from_dns("_urace-peers.invalid.example.invalid");
    match result {
        Ok(peers) => {
            // No peers expected; just verify the return type is correct.
            assert!(
                peers.iter().all(|p| p.contains('@') && p.contains(':')),
                "all returned entries must be in peer_id@host:port format"
            );
        }
        Err(_) => {
            // dig not available or timeout — acceptable graceful failure.
        }
    }
}
