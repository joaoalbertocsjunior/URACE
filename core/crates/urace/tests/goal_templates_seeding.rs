use tempfile::TempDir;
use urace_goals::{Goal, GoalStatus, GoalStore};

fn open_store(dir: &TempDir) -> GoalStore {
    let key = [0u8; 32];
    GoalStore::open(dir.path().join("goals.jsonl"), key).unwrap()
}

/// Simulates what LoopContext::new does when config.goal_templates is non-empty.
fn seed_templates(store: &GoalStore, templates: &[(&str, &str, f64)]) {
    for &(title, target_metric, priority) in templates {
        let already_active = store.active_goals().iter().any(|g| g.title == title);
        if !already_active {
            let slug: String = title
                .chars()
                .map(|c| {
                    if c.is_alphanumeric() {
                        c.to_ascii_lowercase()
                    } else {
                        '-'
                    }
                })
                .collect::<String>()
                .split('-')
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("-");
            let goal = Goal {
                goal_id: format!("template-{slug}"),
                title: title.to_string(),
                scope: target_metric.to_string(),
                status: GoalStatus::Active,
                created_at: "0".to_string(),
                completed_at: None,
                score_delta: Some((priority * 10.0) as i64),
                updated_at_secs: 0,
                pass_count: 0,
                priority: 0,
                ..Default::default()
            };
            let _ = store.create(goal);
        }
    }
}

#[test]
fn goal_templates_seeding() {
    let dir = TempDir::new().unwrap();
    let store = open_store(&dir);

    seed_templates(&store, &[("Reduce latency", "latency_ms", 0.8)]);

    let active = store.active_goals();
    let seeded = active.iter().find(|g| g.title == "Reduce latency");
    assert!(
        seeded.is_some(),
        "template goal must appear in active goals"
    );
    let g = seeded.unwrap();
    assert_eq!(g.scope, "latency_ms");
    assert_eq!(g.score_delta, Some(8)); // (0.8 * 10) as i64
    assert!(g.goal_id.starts_with("template-"));
}

#[test]
fn goal_templates_no_duplicate_on_restart() {
    let dir = TempDir::new().unwrap();
    let store = open_store(&dir);

    // Seed once.
    seed_templates(&store, &[("Reduce API latency", "api_latency", 0.9)]);
    let count_after_first = store.active_goals().len();

    // Seed again (simulates daemon restart) — no duplicate.
    seed_templates(&store, &[("Reduce API latency", "api_latency", 0.9)]);
    assert_eq!(
        store.active_goals().len(),
        count_after_first,
        "duplicate template must not be seeded on restart"
    );
}
