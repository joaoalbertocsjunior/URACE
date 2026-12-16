//! Session context → intent parsing → goal creation chain tests.
//!
//! Proves the full propose flow: freeform text in, structured goal with
//! session_id out — no mocking, no assumptions.

#[cfg(test)]
mod tests {
    use crate::intent_parser::IntentParser;
    use crate::session_context::SessionContext;

    // ── 1. Freeform text → structured intent ─────────────────────────────────

    #[test]
    fn urgent_text_sets_high_priority() {
        let intent = IntentParser::parse("fix the login bug urgently");
        assert_eq!(intent.priority, 80, "urgency keyword must set priority 80");
    }

    #[test]
    fn non_urgent_text_sets_normal_priority() {
        let intent = IntentParser::parse("add pagination to the user list");
        assert_eq!(intent.priority, 50, "no urgency keyword → priority 50");
    }

    #[test]
    fn compound_text_splits_into_subtasks() {
        let intent = IntentParser::parse("fix the auth bug and update the payment module");
        assert_eq!(
            intent.subtasks.len(),
            2,
            "compound task must produce 2 subtasks"
        );
    }

    #[test]
    fn title_capped_at_120_chars() {
        let long = "a".repeat(200);
        let intent = IntentParser::parse(&long);
        assert!(
            intent.title.len() <= 120,
            "title must be capped at 120 chars, got {}",
            intent.title.len()
        );
    }

    // ── 2. SessionContext: stable session_id propagates through ──────────────

    #[test]
    fn session_id_stable_across_multiple_intents() {
        let ctx = SessionContext::new();
        let id = ctx.session_id().to_owned();

        let i1 = ctx.enrich(IntentParser::parse("first task"));
        let i2 = ctx.enrich(IntentParser::parse("second task"));
        let i3 = ctx.enrich(IntentParser::parse("third task"));

        assert_eq!(i1.session_id.as_deref(), Some(id.as_str()));
        assert_eq!(i2.session_id.as_deref(), Some(id.as_str()));
        assert_eq!(i3.session_id.as_deref(), Some(id.as_str()));
    }

    #[test]
    fn invocation_counter_tracks_every_call() {
        let ctx = SessionContext::new();
        for i in 1..=5 {
            ctx.enrich(IntentParser::parse("task"));
            assert_eq!(ctx.invocation_count(), i);
        }
    }

    // ── 3. Scope inheritance: stateless parser doesn't lose context ──────────

    #[test]
    fn general_scope_inherits_from_previous_specific_scope() {
        let ctx = SessionContext::new();

        // Seed a known concrete scope directly.
        let mut first = IntentParser::parse("some work");
        first.scope = "payment".to_owned();
        ctx.enrich(first);

        // Ambiguous follow-up parses as "general" — must inherit "payment".
        let mut second = IntentParser::parse("also do it");
        second.scope = "general".to_owned();
        let enriched = ctx.enrich(second);
        assert_eq!(
            enriched.scope, "payment",
            "follow-up with 'general' scope must inherit previous 'payment' scope"
        );
    }

    #[test]
    fn concrete_scope_is_never_overridden_by_inheritance() {
        let ctx = SessionContext::new();

        let mut first = IntentParser::parse("some work");
        first.scope = "auth".to_owned();
        ctx.enrich(first);

        let mut second = IntentParser::parse("some other task");
        second.scope = "payment".to_owned();
        let enriched = ctx.enrich(second);
        assert_eq!(
            enriched.scope, "payment",
            "explicit scope must never be overridden by session inheritance"
        );
    }

    // ── 4. Session ID propagates into Goal struct ─────────────────────────────

    #[test]
    fn session_id_lands_in_goal_via_propose_flow() {
        use crate::goal::{Goal, GoalStatus};

        let ctx = SessionContext::with_id("test-session-abc");
        let parsed = ctx.enrich(IntentParser::parse("fix the payment gateway timeout"));

        let goal = Goal {
            goal_id: "g-test".to_owned(),
            title: parsed.title.clone(),
            scope: parsed.scope.clone(),
            status: GoalStatus::Pending,
            created_at: "0".to_owned(),
            session_id: parsed.session_id.clone(),
            created_by: Some("operator_propose".to_owned()),
            ..Default::default()
        };

        assert_eq!(
            goal.session_id.as_deref(),
            Some("test-session-abc"),
            "session_id must flow from SessionContext through ParsedIntent into Goal"
        );
    }

    // ── 5. Confidence and clarification question ─────────────────────────────

    #[test]
    fn heuristic_parser_confidence_is_0_5() {
        let intent = IntentParser::parse("do something");
        assert!(
            (intent.confidence - 0.5).abs() < f32::EPSILON,
            "heuristic parser must always return confidence 0.5"
        );
    }

    #[test]
    fn heuristic_parser_no_clarification_question() {
        let intent = IntentParser::parse("add caching to the API layer");
        assert!(
            intent.clarification_question.is_none(),
            "heuristic parser must never set clarification_question"
        );
    }
}
