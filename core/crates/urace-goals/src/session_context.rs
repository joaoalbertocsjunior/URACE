//! Session context layer — bridges stateless intent parsing and goal routing.
//!
//! `SessionContext` holds lightweight continuity state across multiple intent
//! invocations in the same operator session.  It enriches each `ParsedIntent`
//! with:
//!
//! - A stable `session_id` threaded through to `ParsedIntent.session_id`.
//! - Scope inheritance: when the new intent resolves to `"general"` and the
//!   session remembers a concrete scope, the remembered scope is carried forward.
//! - Invocation counter for trace correlation.

use parking_lot::Mutex;
use uuid::Uuid;

use crate::intent_parser::ParsedIntent;

// ---------------------------------------------------------------------------
// Types
// ---------------------------------------------------------------------------

/// Mutable session state (interior-mutability via `Mutex` for `Arc<SessionContext>` use).
struct State {
    last_scope: Option<String>,
    invocation_count: u32,
}

/// Stateful wrapper around intent parsing that maintains session continuity.
///
/// Create once per operator session (e.g., per CLI invocation or WebSocket
/// connection) and call [`enrich`](SessionContext::enrich) after every
/// `IntentParser::parse` or `ClaudeIntentParser::parse` call.
pub struct SessionContext {
    session_id: String,
    state: Mutex<State>,
}

impl SessionContext {
    /// Create a new session with a fresh UUID.
    pub fn new() -> Self {
        Self {
            session_id: Uuid::new_v4().to_string(),
            state: Mutex::new(State {
                last_scope: None,
                invocation_count: 0,
            }),
        }
    }

    /// Create a session with a specific ID (useful for restoring a known session).
    pub fn with_id(session_id: impl Into<String>) -> Self {
        Self {
            session_id: session_id.into(),
            state: Mutex::new(State {
                last_scope: None,
                invocation_count: 0,
            }),
        }
    }

    /// The stable session identifier for this session.
    pub fn session_id(&self) -> &str {
        &self.session_id
    }

    /// How many intents have been enriched in this session.
    pub fn invocation_count(&self) -> u32 {
        self.state.lock().invocation_count
    }

    /// Enrich a freshly-parsed intent with session continuity.
    ///
    /// - Injects `session_id`.
    /// - If `intent.scope == "general"` and the session has seen a concrete scope
    ///   before, inherits the previous scope (stateless parsers have no memory).
    /// - Updates `last_scope` for the next invocation.
    pub fn enrich(&self, mut intent: ParsedIntent) -> ParsedIntent {
        let mut state = self.state.lock();
        state.invocation_count += 1;

        // Inject session ID.
        intent.session_id = Some(self.session_id.clone());

        // Inherit scope from previous invocation when parser falls back to "general".
        if intent.scope == "general" {
            if let Some(ref prev) = state.last_scope {
                intent.scope = prev.clone();
            }
        }

        // Update remembered scope when the parser produced a concrete result.
        if intent.scope != "general" {
            state.last_scope = Some(intent.scope.clone());
        }

        intent
    }
}

impl Default for SessionContext {
    fn default() -> Self {
        Self::new()
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::intent_parser::IntentParser;

    #[test]
    fn enrich_injects_session_id() {
        let ctx = SessionContext::new();
        let intent = IntentParser::parse("fix the login bug");
        let enriched = ctx.enrich(intent);
        assert!(enriched.session_id.is_some());
        assert_eq!(enriched.session_id.as_deref(), Some(ctx.session_id()));
    }

    #[test]
    fn enrich_increments_invocation_count() {
        let ctx = SessionContext::new();
        ctx.enrich(IntentParser::parse("first task"));
        ctx.enrich(IntentParser::parse("second task"));
        assert_eq!(ctx.invocation_count(), 2);
    }

    #[test]
    fn enrich_inherits_scope_on_general() {
        let ctx = SessionContext::new();
        // First intent establishes "auth" scope.
        let first = IntentParser::parse("fix authentication flow");
        let first = ctx.enrich(first);
        let established_scope = first.scope.clone();

        // Second intent is unrelated single word → parses as "general".
        let second = IntentParser::parse("also do it");
        assert_eq!(second.scope, "general");
        let second = ctx.enrich(second);

        // Should have inherited the first scope if it wasn't "general".
        if established_scope != "general" {
            assert_eq!(second.scope, established_scope);
        }
    }

    #[test]
    fn enrich_does_not_inherit_when_scope_explicitly_set() {
        let ctx = SessionContext::with_id("test-session");
        // Seed a previous scope via direct mutation of a ParsedIntent.
        let mut prev = IntentParser::parse("some task");
        prev.scope = "auth".to_owned();
        ctx.enrich(prev);

        // A second intent with an explicit non-"general" scope must keep its own scope.
        let mut second = IntentParser::parse("some other task");
        second.scope = "payment".to_owned();
        let enriched = ctx.enrich(second);
        assert_eq!(enriched.scope, "payment");
    }

    #[test]
    fn session_id_is_stable_across_invocations() {
        let ctx = SessionContext::new();
        let id = ctx.session_id().to_owned();
        ctx.enrich(IntentParser::parse("task one"));
        ctx.enrich(IntentParser::parse("task two"));
        assert_eq!(ctx.session_id(), id);
    }

    #[test]
    fn with_id_uses_provided_id() {
        let ctx = SessionContext::with_id("my-session-123");
        let intent = IntentParser::parse("do something");
        let enriched = ctx.enrich(intent);
        assert_eq!(enriched.session_id.as_deref(), Some("my-session-123"));
    }
}
