//! Network subcommand handlers for the `urace` CLI.
//!
//! Covers: network bootstrap, peers, status, reputation, bootstrap-node.

use anyhow::Result;
use std::path::Path;

use crate::cli::{BootstrapNodeCmd, NetworkCommands};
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
            let reachable = tokio::time::timeout(std::time::Duration::from_secs(3), async {
                let transport = urace_p2p::transport::UdpTransport::bind("127.0.0.1:0")
                    .await
                    .ok()?;
                let ping = urace_p2p::transport::KademliaMessage::Ping {
                    node_id: "cli".to_owned(),
                    transaction_id: uuid_v4(),
                };
                transport.send(host_port, &ping).await.ok()?;
                Some(())
            })
            .await
            .ok()
            .flatten()
            .is_some();

            let status = if reachable {
                "reachable"
            } else {
                "unreachable (not running)"
            };
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"addr": addr, "persisted": true, "probe": status})
                );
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
                println!(
                    "{}",
                    serde_json::json!({"enabled": enabled, "peers": peer_count, "port": port})
                );
            } else {
                let state = if enabled { "enabled" } else { "disabled" };
                println!("P2P: {state} | peers: {peer_count} | port: {port}");
            }
        }
        NetworkCommands::BootstrapNode { cmd } => {
            handle_bootstrap_node(root, cmd, json_mode).await?;
        }

        NetworkCommands::Reputation => {
            let snap_path = root.join("state").join("peer_reputation.json");
            let scores: Vec<(String, f64)> = std::fs::read_to_string(&snap_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or_default();
            if json_mode {
                println!(
                    "{}",
                    serde_json::to_string_pretty(&scores).unwrap_or_default()
                );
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

// ── bootstrap-node ────────────────────────────────────────────────────────────

/// File names written under `state/` by the running bootstrap node.
const BOOTSTRAP_ADDR_FILE: &str = "bootstrap_node.addr";
const BOOTSTRAP_PID_FILE: &str = "bootstrap_node.pid";
const BOOTSTRAP_PEER_ID_FILE: &str = "bootstrap_node.peer_id";

/// Load or create a stable peer_id for this bootstrap node.
/// Persisted to `state/bootstrap_node.peer_id` so the address is stable across restarts.
fn load_or_create_peer_id(state_dir: &Path) -> anyhow::Result<String> {
    let path = state_dir.join(BOOTSTRAP_PEER_ID_FILE);
    if path.exists() {
        let id = std::fs::read_to_string(&path)?.trim().to_owned();
        if !id.is_empty() {
            return Ok(id);
        }
    }
    let id = uuid::Uuid::new_v4().simple().to_string();
    std::fs::create_dir_all(state_dir)?;
    std::fs::write(&path, &id)?;
    Ok(id)
}

/// Format the peer address string used in config files and DNS TXT records.
pub fn format_bootstrap_addr(peer_id: &str, host: &str, port: u16) -> String {
    format!("{peer_id}@{host}:{port}")
}

async fn handle_bootstrap_node(
    root: &Path,
    cmd: BootstrapNodeCmd,
    json_mode: bool,
) -> anyhow::Result<()> {
    let state_dir = root.join("state");
    match cmd {
        BootstrapNodeCmd::Start { port } => {
            std::fs::create_dir_all(&state_dir)?;
            let peer_id = load_or_create_peer_id(&state_dir)?;

            let cfg = urace_p2p::p2p_service::P2PServiceConfig {
                port,
                bootstrap_peers: vec![],
                relay_only: false,
                peer_id: peer_id.clone(),
                max_peers: 500,
                advertise: true,
                stun_server: "stun.l.google.com:19302".to_owned(),
                dns_seeds: vec![],
                mdns_disabled: false,
                solo_mode: false,
                use_libp2p: false,
            };
            let mut svc = urace_p2p::p2p_service::P2PService::new(cfg);
            svc.start_async()
                .await
                .map_err(|e| anyhow::anyhow!("bootstrap node failed to start: {e}"))?;

            // Derive the external address for the addr file.
            let host = svc
                .external_addr
                .map(|a| a.ip().to_string())
                .unwrap_or_else(|| "127.0.0.1".to_owned());
            let addr = format_bootstrap_addr(&peer_id, &host, port);

            std::fs::write(state_dir.join(BOOTSTRAP_ADDR_FILE), &addr)?;
            std::fs::write(
                state_dir.join(BOOTSTRAP_PID_FILE),
                std::process::id().to_string(),
            )?;

            let txt_record = format!("_urace-peers.urace.dev IN TXT \"{addr}\"");
            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({
                        "addr": addr,
                        "pid": std::process::id(),
                        "dns_txt": txt_record,
                    })
                );
            } else {
                println!("Bootstrap node started");
                println!("  addr : {addr}");
                println!("  pid  : {}", std::process::id());
                println!();
                println!("DNS TXT record to publish:");
                println!("  {txt_record}");
                println!();
                println!("Press Ctrl-C to stop.");
            }

            tokio::signal::ctrl_c().await?;
            println!("\nBootstrap node stopped.");
        }

        BootstrapNodeCmd::Status => {
            let addr_path = state_dir.join(BOOTSTRAP_ADDR_FILE);
            let pid_path = state_dir.join(BOOTSTRAP_PID_FILE);

            if !addr_path.exists() {
                if json_mode {
                    println!("{}", serde_json::json!({"running": false, "addr": null}));
                } else {
                    println!(
                        "Bootstrap node not started — run `urace network bootstrap-node start`"
                    );
                }
                return Ok(());
            }

            let addr = std::fs::read_to_string(&addr_path)?.trim().to_owned();
            let pid_str = std::fs::read_to_string(&pid_path).unwrap_or_default();
            let pid: u32 = pid_str.trim().parse().unwrap_or(0);

            // Check if the PID is still alive (Linux: /proc/<pid> exists).
            let running = pid > 0 && std::path::Path::new(&format!("/proc/{pid}")).exists();

            if json_mode {
                println!(
                    "{}",
                    serde_json::json!({"running": running, "addr": addr, "pid": pid})
                );
            } else {
                let state = if running { "running" } else { "stopped" };
                println!("Bootstrap node: {state}");
                println!("  addr : {addr}");
                if pid > 0 {
                    println!("  pid  : {pid}");
                }
            }
        }

        BootstrapNodeCmd::Addr => {
            let addr_path = state_dir.join(BOOTSTRAP_ADDR_FILE);
            if !addr_path.exists() {
                anyhow::bail!(
                    "no bootstrap node addr found — run `urace network bootstrap-node start` first"
                );
            }
            let addr = std::fs::read_to_string(&addr_path)?.trim().to_owned();
            println!("{addr}");
        }
    }
    Ok(())
}
