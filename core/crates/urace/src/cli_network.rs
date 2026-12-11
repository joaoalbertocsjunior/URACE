//! Network subcommand handlers for the `urace` CLI.
//!
//! Covers: network bootstrap, peers, status, reputation.

use anyhow::Result;
use std::path::Path;

use crate::cli::NetworkCommands;
use crate::config;
use crate::runtime_loop;

fn uuid_v4() -> String {
    uuid::Uuid::new_v4().to_string()
}

pub async fn handle_network(
    root: &Path,
    cmd: NetworkCommands,
    config_path: Option<&Path>,
    mut cfg: config::RuntimeConfig,
    json_mode: bool,
) -> Result<()> {
    match cmd {
        NetworkCommands::Bootstrap { addr } => {
            // Validate format: peer_id@host:port
            if !addr.contains('@') {
                anyhow::bail!("invalid format: expected peer_id@host:port, got '{addr}'");
            }
            let (_, host_port) = addr.split_once('@').unwrap();

            // Persist to config.
            if !cfg.network.bootstrap_peers.contains(&addr) {
                cfg.network.bootstrap_peers.push(addr.clone());
                let path = config_path
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| root.join("config.yaml"));
                if let Err(e) = config::save(&cfg, &path) {
                    eprintln!("Warning: could not save config: {e}");
                }
            }

            // Probe reachability via one-shot Ping.
            let reachable = tokio::time::timeout(
                std::time::Duration::from_secs(3),
                async {
                    let transport = urace_p2p::transport::UdpTransport::bind("127.0.0.1:0").await.ok()?;
                    let ping = urace_p2p::transport::KademliaMessage::Ping {
                        node_id: "cli".to_owned(),
                        transaction_id: uuid_v4(),
                    };
                    transport.send(host_port, &ping).await.ok()?;
                    Some(())
                },
            )
            .await
            .ok()
            .flatten()
            .is_some();

            let status = if reachable { "reachable" } else { "unreachable (not running)" };
            if json_mode {
                println!("{}", serde_json::json!({"addr": addr, "persisted": true, "probe": status}));
            } else {
                println!("Peer added to bootstrap list; probe: {status}");
            }
        }

        NetworkCommands::Peers => {
            let peers_path = root.join("state").join("p2p_peers.json");
            if !peers_path.exists() {
                if json_mode {
                    println!("{{\"peers\":[]}}");
                } else {
                    println!("No peer data yet — start the daemon to populate.");
                }
                return Ok(());
            }
            let raw = std::fs::read_to_string(&peers_path)?;
            if json_mode {
                println!("{raw}");
            } else {
                let v: serde_json::Value = serde_json::from_str(&raw).unwrap_or_default();
                let count = v.get("peer_count").and_then(|v| v.as_u64()).unwrap_or(0);
                let port = v.get("port").and_then(|v| v.as_u64()).unwrap_or(7301);
                println!("P2P peers: {count} (port {port})");
            }
        }

        NetworkCommands::Status => {
            let status = runtime_loop::load_status(root).unwrap_or_default();
            let peer_count = status.p2p_peer_count;
            let port = cfg.network.port;
            let enabled = cfg.network.enabled;
            if json_mode {
                println!("{}", serde_json::json!({"enabled": enabled, "peers": peer_count, "port": port}));
            } else {
                let state = if enabled { "enabled" } else { "disabled" };
                println!("P2P: {state} | peers: {peer_count} | port: {port}");
            }
        }
        NetworkCommands::Reputation => {
            let snap_path = root.join("state").join("peer_reputation.json");
            let scores: Vec<(String, f64)> = std::fs::read_to_string(&snap_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            if json_mode {
                println!("{}", serde_json::to_string_pretty(&scores).unwrap_or_default());
            } else if scores.is_empty() {
                println!("No peer reputation data recorded yet.");
            } else {
                println!("{:<64}  score", "peer_id");
                println!("{:-<72}", "");
                for (peer_id, score) in scores.iter().take(10) {
                    println!("{peer_id:<64}  {score:.4}");
                }
            }
        }
    }

    Ok(())
}
