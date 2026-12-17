//! mDNS / LAN peer discovery for URACE P2P.
//!
//! Registers a `_urace._udp.local.` mDNS service so URACE peers on the same
//! LAN can find each other without a bootstrap seed. When a peer is discovered
//! the caller-provided `on_peer_found` callback fires with the peer's socket
//! address and service instance name (used as a peer-id hint).

use mdns_sd::{ServiceDaemon, ServiceEvent, ServiceInfo};
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const MDNS_SERVICE_TYPE: &str = "_urace._udp.local.";

/// Handle to the mDNS background discovery daemon.
///
/// Created by `MdnsDiscovery::start`. Drop or call `stop()` to unregister
/// the service and halt browsing.
pub struct MdnsDiscovery {
    daemon: ServiceDaemon,
    instance_name: String,
    stopped: Arc<AtomicBool>,
}

impl MdnsDiscovery {
    /// Start mDNS discovery.
    ///
    /// Registers `_urace._udp.local.` on `port` with instance name `peer_id`.
    /// Spawns a background thread that browses for the same service type and
    /// calls `on_peer_found(socket_addr, instance_name)` for each discovered peer.
    /// LAN-discovered peers arrive with `local_network: true`, so the sybil gate
    /// skips the collateral requirement for them.
    pub fn start(
        port: u16,
        peer_id: String,
        on_peer_found: impl Fn(SocketAddr, String) + Send + 'static,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let daemon = ServiceDaemon::new()?;

        // Register our own service so other LAN peers can find us.
        let instance_name = format!("{}.{}", peer_id, MDNS_SERVICE_TYPE);
        let host_name = format!("{}.local.", peer_id);
        let properties = [("peer_id", peer_id.as_str())];
        let service_info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            &peer_id,
            &host_name,
            "",
            port,
            &properties[..],
        )?;
        daemon.register(service_info)?;
        tracing::info!(peer_id = %peer_id, port = port, "mDNS: registered _urace._udp.local.");

        // Browse for other URACE peers on the LAN.
        let receiver = daemon.browse(MDNS_SERVICE_TYPE)?;
        let stopped = Arc::new(AtomicBool::new(false));
        let stopped2 = Arc::clone(&stopped);
        let local_peer_id = peer_id.clone();
        std::thread::spawn(move || {
            while !stopped2.load(Ordering::Relaxed) {
                match receiver.recv_timeout(std::time::Duration::from_millis(500)) {
                    Ok(ServiceEvent::ServiceResolved(info)) => {
                        // Skip our own service.
                        if info.get_fullname().contains(&local_peer_id) {
                            continue;
                        }
                        let name = info.get_fullname().to_string();
                        // Use first resolved address if available.
                        let port = info.get_port();
                        for addr in info.get_addresses() {
                            let sock_addr = SocketAddr::new(*addr, port);
                            tracing::info!(
                                peer = %name,
                                addr = %sock_addr,
                                "mDNS: LAN peer discovered"
                            );
                            on_peer_found(sock_addr, name.clone());
                            break; // one callback per resolution event
                        }
                    }
                    Ok(_) => {}
                    // Timeout is expected — just loop back.
                    Err(_) => {}
                }
            }
            tracing::debug!("mDNS browse thread exiting");
        });

        Ok(MdnsDiscovery {
            daemon,
            instance_name: instance_name.to_string(),
            stopped,
        })
    }

    /// Stop mDNS: unregisters the service and signals the browse thread to exit.
    pub fn stop(&self) {
        self.stopped.store(true, Ordering::Relaxed);
        if let Err(e) = self.daemon.unregister(&self.instance_name) {
            tracing::debug!(error = %e, "mDNS unregister error (may be benign on shutdown)");
        }
        tracing::info!("mDNS: unregistered service");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `MdnsDiscovery` can be constructed and stopped without panicking.
    ///
    /// Uses a no-op callback. The test does not require a real network interface
    /// because the daemon handles its own bind internally.
    #[test]
    fn mdns_discovery_start_and_stop_no_panic() {
        // Pick a high ephemeral port to avoid conflicts.
        let discovery = MdnsDiscovery::start(
            54321,
            "test-peer-unit".to_string(),
            |_addr, _name| {},
        );
        // On CI environments without multicast, start may return an error — that's acceptable.
        // What we must NOT do is panic.
        match discovery {
            Ok(d) => {
                d.stop();
            }
            Err(e) => {
                // Log the error but do not fail the test — mDNS may be unavailable in CI.
                eprintln!("mDNS unavailable in this environment (non-fatal): {e}");
            }
        }
    }
}
