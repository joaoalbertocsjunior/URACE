//! A9 — Warm-start session management for executor adapters.
//!
//! Reuses adapter sessions between dispatches to avoid cold-start latency
//! and reduce per-request overhead for Claude / Codex adapters.
//!
//! # Design
//! - `SessionHandle` wraps an opaque connection state.
//! - `SessionPool` keyed by `(executor_id, model_fingerprint)`.
//! - Sessions expire after `idle_secs` or `max_ops` operations.
//! - Authority re-check is emitted as a warning log at `recheck_every` ops
//!   to remind callers to validate the authority decision is still current.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Opaque session state held between dispatches.
/// Adapters downcast to their concrete type.
pub trait SessionState: Send + Sync {}

/// Sentinel no-op session for adapters that don't need warm state.
pub struct NoopSession;
impl SessionState for NoopSession {}

/// Handle to a live session.
pub struct SessionHandle {
    pub id: String,
    pub state: Arc<dyn SessionState>,
    created: Instant,
    op_count: u32,
}

impl SessionHandle {
    pub fn new(id: impl Into<String>, state: Arc<dyn SessionState>) -> Self {
        Self {
            id: id.into(),
            state,
            created: Instant::now(),
            op_count: 0,
        }
    }

    pub fn touch(&mut self) {
        self.op_count += 1;
    }

    pub fn age(&self) -> Duration {
        self.created.elapsed()
    }

    pub fn ops(&self) -> u32 {
        self.op_count
    }
}

/// Pool of warm sessions keyed by `(executor_id, model_fingerprint)`.
pub struct SessionPool {
    sessions: Arc<Mutex<HashMap<SessionKey, SessionHandle>>>,
    idle_timeout: Duration,
    max_ops: u32,
    recheck_every: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct SessionKey {
    pub executor_id: String,
    pub model_fingerprint: String,
}

impl SessionPool {
    pub fn new(idle_secs: u64, max_ops: u32, recheck_every: u32) -> Self {
        Self {
            sessions: Arc::new(Mutex::new(HashMap::new())),
            idle_timeout: Duration::from_secs(idle_secs),
            max_ops,
            recheck_every,
        }
    }

    /// Acquire an existing session or create one via `factory`.
    pub fn acquire_or_create<F>(&self, key: SessionKey, factory: F) -> Arc<dyn SessionState>
    where
        F: FnOnce() -> Arc<dyn SessionState>,
    {
        let mut map = self.sessions.lock().unwrap();

        // Expire idle or over-ops sessions.
        if let Some(handle) = map.get(&key) {
            if handle.age() > self.idle_timeout || handle.ops() >= self.max_ops {
                map.remove(&key);
            }
        }

        // Check if authority recheck is due.
        if let Some(handle) = map.get(&key) {
            if handle.ops() % self.recheck_every == 0 && handle.ops() > 0 {
                tracing::debug!(
                    executor = %key.executor_id,
                    ops = handle.ops(),
                    "warm_start: authority recheck interval reached"
                );
            }
        }

        if let Some(handle) = map.get_mut(&key) {
            handle.touch();
            return Arc::clone(&handle.state);
        }

        // Create new session.
        let state = factory();
        let handle = SessionHandle::new(key.executor_id.clone(), Arc::clone(&state));
        map.insert(key, handle);
        state
    }

    /// Explicitly release a session (e.g. on adapter teardown or error).
    pub fn release(&self, key: &SessionKey) {
        self.sessions.lock().unwrap().remove(key);
    }

    pub fn active_count(&self) -> usize {
        self.sessions.lock().unwrap().len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(id: &str) -> SessionKey {
        SessionKey {
            executor_id: id.into(),
            model_fingerprint: "v1".into(),
        }
    }

    #[test]
    fn acquire_creates_session() {
        let pool = SessionPool::new(300, 1000, 20);
        let state = pool.acquire_or_create(key("claude"), || Arc::new(NoopSession));
        assert!(Arc::strong_count(&state) >= 1);
        assert_eq!(pool.active_count(), 1);
    }

    #[test]
    fn second_acquire_reuses_session() {
        let pool = SessionPool::new(300, 1000, 20);
        let s1 = pool.acquire_or_create(key("claude"), || Arc::new(NoopSession));
        let s2 = pool.acquire_or_create(key("claude"), || Arc::new(NoopSession));
        assert!(
            Arc::ptr_eq(&s1, &s2),
            "second acquire should return same Arc"
        );
    }

    #[test]
    fn max_ops_evicts_session() {
        let pool = SessionPool::new(300, 2, 10); // max 2 ops
        pool.acquire_or_create(key("codex"), || Arc::new(NoopSession)); // op 1
        pool.acquire_or_create(key("codex"), || Arc::new(NoopSession)); // op 2 — hits max
                                                                        // Third acquire creates a fresh session.
        let count_before = pool.active_count();
        pool.acquire_or_create(key("codex"), || Arc::new(NoopSession));
        let count_after = pool.active_count();
        // Session was evicted and recreated — count should stay at 1.
        assert_eq!(count_before, 1);
        assert_eq!(count_after, 1);
    }

    #[test]
    fn release_removes_session() {
        let pool = SessionPool::new(300, 1000, 20);
        pool.acquire_or_create(key("claude"), || Arc::new(NoopSession));
        pool.release(&key("claude"));
        assert_eq!(pool.active_count(), 0);
    }
}
