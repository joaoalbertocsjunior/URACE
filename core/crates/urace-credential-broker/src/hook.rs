//! Declarative hooks. Operators cannot supply code — only `HookSpec` records
//! that name an event mask, a governance-approved webhook URL, and a per-epoch
//! rate limit. The runtime itself (consumer of this crate) is responsible for
//! the network dispatch; this module owns the registry + dispatch trait.

use crate::audit::AuditEvent;
use crate::errors::BrokerError;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Event mask bits — events the hook subscribes to.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(rename_all = "snake_case")]
pub enum HookEvent {
    LeaseGranted,
    LeaseRevoked,
    Rotated,
    Ingested,
    PolicyUpdated,
}

impl HookEvent {
    pub fn of(event: &AuditEvent) -> Self {
        match event {
            AuditEvent::LeaseGranted { .. } => HookEvent::LeaseGranted,
            AuditEvent::LeaseRevoked { .. } => HookEvent::LeaseRevoked,
            AuditEvent::Rotated { .. } => HookEvent::Rotated,
            AuditEvent::Ingested { .. } => HookEvent::Ingested,
            AuditEvent::PolicyUpdated { .. } => HookEvent::PolicyUpdated,
        }
    }
}

/// Declarative hook spec. Webhook URL **must** be `https://` and
/// operator-approved via governance; this module performs the `https` check,
/// the governance-signed allowlist is enforced by the consumer runtime.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HookSpec {
    pub version: u32,
    pub name: String,
    pub events: BTreeSet<HookEvent>,
    pub webhook_url: String,
    /// Maximum fires per epoch; 0 = unlimited.
    pub rate_limit_per_epoch: u32,
}

impl HookSpec {
    /// Validate the URL shape. Governance-allowlist check is layered on top
    /// by the consuming runtime; this is a minimum-sanity gate.
    pub fn validate(&self) -> Result<(), BrokerError> {
        if !self.webhook_url.starts_with("https://") {
            return Err(BrokerError::HookError(format!(
                "webhook_url must be https:// — got {}",
                self.webhook_url
            )));
        }
        if self.name.is_empty() {
            return Err(BrokerError::HookError("hook name must be non-empty".into()));
        }
        Ok(())
    }
}

/// Dispatch trait. Consumers implement real HTTP + mTLS; this crate ships
/// a null dispatcher that only records invocations for tests.
pub trait HookDispatcher: Send + Sync {
    fn dispatch(&self, spec: &HookSpec, event: &AuditEvent) -> Result<(), BrokerError>;
}

/// No-op dispatcher. Used by the broker when hooks are disabled and by tests
/// to assert fire counts without needing a real webhook.
#[derive(Default)]
pub struct NullHookDispatcher {
    counter: std::sync::Mutex<u64>,
}

impl NullHookDispatcher {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn count(&self) -> u64 {
        *self.counter.lock().unwrap()
    }
}

impl HookDispatcher for NullHookDispatcher {
    fn dispatch(&self, _spec: &HookSpec, _event: &AuditEvent) -> Result<(), BrokerError> {
        *self.counter.lock().unwrap() += 1;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn https_spec() -> HookSpec {
        HookSpec {
            version: 1,
            name: "oncall".into(),
            events: [HookEvent::LeaseGranted].into_iter().collect(),
            webhook_url: "https://alerts.example/urace".into(),
            rate_limit_per_epoch: 60,
        }
    }

    #[test]
    fn http_url_rejected() {
        let mut spec = https_spec();
        spec.webhook_url = "http://plain.example/x".into();
        assert!(matches!(spec.validate(), Err(BrokerError::HookError(_))));
    }

    #[test]
    fn https_url_passes() {
        assert!(https_spec().validate().is_ok());
    }

    #[test]
    fn empty_name_rejected() {
        let mut spec = https_spec();
        spec.name = "".into();
        assert!(matches!(spec.validate(), Err(BrokerError::HookError(_))));
    }

    #[test]
    fn hook_event_of_matches_audit_variant() {
        let ev = AuditEvent::LeaseGranted {
            cred_id: "c".into(),
            subject: "s".into(),
            fingerprint_hex: "ff".into(),
            epoch: 1,
        };
        assert_eq!(HookEvent::of(&ev), HookEvent::LeaseGranted);
    }

    #[test]
    fn null_dispatcher_counts_fires() {
        let d = NullHookDispatcher::new();
        let spec = https_spec();
        let ev = AuditEvent::LeaseGranted {
            cred_id: "c".into(),
            subject: "s".into(),
            fingerprint_hex: "ff".into(),
            epoch: 1,
        };
        d.dispatch(&spec, &ev).unwrap();
        d.dispatch(&spec, &ev).unwrap();
        assert_eq!(d.count(), 2);
    }
}
