//! Phase 4: ServiceRegistry — Autonolas ServiceRegistry adaptation for URACE.
//!
//! Tracks active service entries (mech instances) and their lifecycle state.
//! When a service's global karma drops below `KARMA_MIN_FOR_ACTIVE`, the
//! service is automatically suspended (not evicted — it can recover).
//!
//! # Key invariants
//! - Services are registered with a unique `service_id`.
//! - State transitions: `Active → Suspended → Active` (recovery) or `Active → Terminated`.
//! - `ServiceRegistry::sync_karma()` checks karma for all services and suspends
//!   any whose karma falls below threshold; recovering services are reactivated.
//! - The registry is in-memory; persistence is the caller's responsibility.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// Minimum global karma (integer epoch score) for a service to remain active.
/// Below this, the service is auto-suspended.
pub const SERVICE_MIN_KARMA_FOR_ACTIVE: i64 = -50;

/// Service lifecycle state.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServiceState {
    /// Service is healthy and accepting tasks.
    Active,
    /// Service has been suspended due to low karma or manual override.
    /// It can transition back to `Active` when karma recovers.
    Suspended,
    /// Service has been permanently removed from the registry.
    Terminated,
}

impl ServiceState {
    pub fn is_active(&self) -> bool {
        matches!(self, ServiceState::Active)
    }
}

/// A registered service (mech) entry.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServiceEntry {
    /// Unique service identifier (maps to peer_id in the routing table).
    pub service_id: String,
    /// Human-readable name.
    pub name: String,
    /// Service endpoint (ip:port or URL).
    pub endpoint: String,
    /// Supported capability identifiers (e.g. "subprocess", "cloud-llm").
    pub capabilities: Vec<String>,
    /// Current lifecycle state.
    pub state: ServiceState,
    /// Epoch at which this entry was registered.
    pub registered_at_epoch: u64,
    /// Last known global karma score (updated by `sync_karma()`).
    pub last_known_karma: i64,
}

impl ServiceEntry {
    pub fn new(
        service_id: impl Into<String>,
        name: impl Into<String>,
        endpoint: impl Into<String>,
        capabilities: Vec<String>,
        epoch: u64,
    ) -> Self {
        ServiceEntry {
            service_id: service_id.into(),
            name: name.into(),
            endpoint: endpoint.into(),
            capabilities,
            state: ServiceState::Active,
            registered_at_epoch: epoch,
            last_known_karma: 0,
        }
    }
}

/// In-memory service registry.
///
/// Wraps a `HashMap<service_id, ServiceEntry>` and provides karma-aware
/// lifecycle management.
pub struct ServiceRegistry {
    entries: HashMap<String, ServiceEntry>,
}

impl ServiceRegistry {
    pub fn new() -> Self {
        ServiceRegistry {
            entries: HashMap::new(),
        }
    }

    /// Register a new service. Replaces any existing entry with the same `service_id`.
    pub fn register(&mut self, entry: ServiceEntry) {
        self.entries.insert(entry.service_id.clone(), entry);
    }

    /// Terminate a service, removing it from the active set.
    ///
    /// Terminated services remain in the registry with `ServiceState::Terminated`
    /// for audit purposes but will not be returned by `active_services()`.
    pub fn terminate(&mut self, service_id: &str) -> bool {
        if let Some(entry) = self.entries.get_mut(service_id) {
            entry.state = ServiceState::Terminated;
            true
        } else {
            false
        }
    }

    /// Sync karma for a single service: suspend if karma is below threshold,
    /// reactivate if it has recovered.
    ///
    /// Returns `true` if the service state changed.
    pub fn sync_service_karma(&mut self, service_id: &str, karma: i64) -> bool {
        let entry = match self.entries.get_mut(service_id) {
            Some(e) => e,
            None => return false,
        };

        // Terminated services are not affected by karma recovery.
        if entry.state == ServiceState::Terminated {
            return false;
        }

        entry.last_known_karma = karma;

        if karma < SERVICE_MIN_KARMA_FOR_ACTIVE && entry.state == ServiceState::Active {
            entry.state = ServiceState::Suspended;
            true
        } else if karma >= SERVICE_MIN_KARMA_FOR_ACTIVE && entry.state == ServiceState::Suspended {
            entry.state = ServiceState::Active;
            true
        } else {
            false
        }
    }

    /// Sync karma for all services using the provided `karma_fn`.
    ///
    /// `karma_fn(service_id) -> i64` should return the current effective karma.
    /// Returns the number of services whose state changed.
    pub fn sync_all_karma<F>(&mut self, mut karma_fn: F) -> usize
    where
        F: FnMut(&str) -> i64,
    {
        let ids: Vec<String> = self.entries.keys().cloned().collect();
        let mut changed = 0;
        for id in &ids {
            let karma = karma_fn(id);
            if self.sync_service_karma(id, karma) {
                changed += 1;
            }
        }
        changed
    }

    /// Return all currently active service entries.
    pub fn active_services(&self) -> Vec<&ServiceEntry> {
        self.entries
            .values()
            .filter(|e| e.state.is_active())
            .collect()
    }

    /// Return the entry for a given `service_id`, or `None` if not found.
    pub fn get(&self, service_id: &str) -> Option<&ServiceEntry> {
        self.entries.get(service_id)
    }

    /// Total number of registered services (all states).
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Return services that support all of the specified `capabilities`.
    pub fn services_with_capabilities(&self, capabilities: &[&str]) -> Vec<&ServiceEntry> {
        self.entries
            .values()
            .filter(|e| {
                e.state.is_active()
                    && capabilities
                        .iter()
                        .all(|cap| e.capabilities.contains(&cap.to_string()))
            })
            .collect()
    }
}

impl Default for ServiceRegistry {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(id: &str) -> ServiceEntry {
        ServiceEntry::new(id, id, "127.0.0.1:9000", vec!["subprocess".into()], 0)
    }

    #[test]
    fn register_and_active() {
        let mut reg = ServiceRegistry::new();
        reg.register(entry("svc-1"));
        assert_eq!(reg.active_services().len(), 1);
        assert_eq!(reg.len(), 1);
    }

    #[test]
    fn terminate_moves_to_terminated() {
        let mut reg = ServiceRegistry::new();
        reg.register(entry("svc-t"));
        assert!(reg.terminate("svc-t"));
        assert_eq!(reg.active_services().len(), 0);
        assert_eq!(reg.get("svc-t").unwrap().state, ServiceState::Terminated);
    }

    #[test]
    fn low_karma_suspends_service() {
        let mut reg = ServiceRegistry::new();
        reg.register(entry("svc-karma"));
        let changed = reg.sync_service_karma("svc-karma", SERVICE_MIN_KARMA_FOR_ACTIVE - 1);
        assert!(changed, "state should change");
        assert_eq!(reg.get("svc-karma").unwrap().state, ServiceState::Suspended);
        assert_eq!(reg.active_services().len(), 0);
    }

    #[test]
    fn karma_recovery_reactivates_service() {
        let mut reg = ServiceRegistry::new();
        reg.register(entry("svc-recover"));
        reg.sync_service_karma("svc-recover", SERVICE_MIN_KARMA_FOR_ACTIVE - 1);
        assert_eq!(
            reg.get("svc-recover").unwrap().state,
            ServiceState::Suspended
        );
        // Recovery.
        let changed = reg.sync_service_karma("svc-recover", SERVICE_MIN_KARMA_FOR_ACTIVE);
        assert!(changed, "recovery should change state");
        assert_eq!(reg.get("svc-recover").unwrap().state, ServiceState::Active);
    }

    #[test]
    fn terminated_service_ignores_karma_sync() {
        let mut reg = ServiceRegistry::new();
        reg.register(entry("svc-dead"));
        reg.terminate("svc-dead");
        let changed = reg.sync_service_karma("svc-dead", 100);
        assert!(
            !changed,
            "terminated service should not be reactivated by karma"
        );
        assert_eq!(reg.get("svc-dead").unwrap().state, ServiceState::Terminated);
    }

    #[test]
    fn sync_all_karma_counts_changes() {
        let mut reg = ServiceRegistry::new();
        reg.register(entry("a"));
        reg.register(entry("b"));
        reg.register(entry("c"));
        // Drop a and b below threshold, keep c above.
        let changed = reg.sync_all_karma(|id| match id {
            "a" | "b" => SERVICE_MIN_KARMA_FOR_ACTIVE - 10,
            _ => 100,
        });
        assert_eq!(changed, 2, "a and b should be suspended");
    }

    #[test]
    fn services_with_capabilities_filters_correctly() {
        let mut reg = ServiceRegistry::new();
        let mut e = entry("multi-cap");
        e.capabilities = vec!["subprocess".into(), "cloud-llm".into()];
        reg.register(e);
        reg.register(entry("subprocess-only"));

        let matches = reg.services_with_capabilities(&["cloud-llm"]);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].service_id, "multi-cap");
    }
}
