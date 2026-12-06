use tempfile::TempDir;
use urace_ledger::Journal;
use urace_state::asset_registry::AssetRegistry;

fn open_registry(dir: &TempDir) -> AssetRegistry {
    let journal = Journal::open(dir.path().join("registry.jsonl"), [0u8; 32]).unwrap();
    AssetRegistry::open(journal).unwrap()
}

#[test]
fn asset_registry_earn_records() {
    let dir = TempDir::new().unwrap();
    let registry = open_registry(&dir);

    registry
        .register("feature-1", "peer-a", None, None, vec!["planning".into()])
        .unwrap();

    registry
        .record_usage_earn("feature-1", "peer-b", 100, None)
        .unwrap();

    let asset = registry.get("feature-1").unwrap();
    assert_eq!(asset.total_uses, 1);
    assert_eq!(asset.cumulative_earn_units, 100);
}

#[test]
fn asset_registry_earn_replay() {
    let dir = TempDir::new().unwrap();

    {
        let registry = open_registry(&dir);
        registry
            .register("feature-1", "peer-a", None, None, vec!["planning".into()])
            .unwrap();
        registry
            .record_usage_earn("feature-1", "peer-b", 100, None)
            .unwrap();
    }

    // Re-open and replay journal.
    let registry2 = open_registry(&dir);
    let asset = registry2.get("feature-1").unwrap();
    assert_eq!(asset.total_uses, 1);
    assert_eq!(asset.cumulative_earn_units, 100);
}

#[test]
fn asset_registry_earn_accumulates() {
    let dir = TempDir::new().unwrap();
    let registry = open_registry(&dir);

    registry
        .register("feature-1", "peer-a", None, None, vec!["planning".into()])
        .unwrap();

    registry
        .record_usage_earn("feature-1", "peer-b", 100, None)
        .unwrap();
    registry
        .record_usage_earn("feature-1", "peer-c", 200, None)
        .unwrap();

    let asset = registry.get("feature-1").unwrap();
    assert_eq!(asset.total_uses, 2);
    assert_eq!(asset.cumulative_earn_units, 300);
}
