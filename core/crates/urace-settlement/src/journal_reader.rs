use crate::settlement_manager::SettlementRecord;
use std::path::Path;

/// Scans `state/settlement_records.jsonl` to retrieve settlement records for a goal.
///
/// Reads JSONL line-by-line; each line is a JSON-serialized `SettlementRecord`.
/// Lines that fail to deserialize are silently skipped (graceful degradation for old records).
pub struct SettlementJournalReader {
    jsonl_path: std::path::PathBuf,
}

impl SettlementJournalReader {
    /// Open a reader for the given JSONL file path.
    pub fn new(path: impl AsRef<Path>) -> Self {
        SettlementJournalReader {
            jsonl_path: path.as_ref().to_owned(),
        }
    }

    /// Open a reader at the default path under `state_dir`.
    pub fn for_state_dir(state_dir: impl AsRef<Path>) -> Self {
        Self::new(state_dir.as_ref().join("settlement_records.jsonl"))
    }

    /// Return all `SettlementRecord`s whose `goal_id` matches `goal_id`.
    ///
    /// Linear scan of the JSONL file. Acceptable for operator debugging.
    pub fn settlements_for_goal(&self, goal_id: &str) -> Vec<SettlementRecord> {
        self.read_all()
            .into_iter()
            .filter(|r| r.goal_id.as_deref() == Some(goal_id))
            .collect()
    }

    /// Return all settlement records in the JSONL file.
    pub fn read_all(&self) -> Vec<SettlementRecord> {
        let content = match std::fs::read_to_string(&self.jsonl_path) {
            Ok(c) => c,
            Err(_) => return vec![],
        };
        content
            .lines()
            .filter_map(|line| serde_json::from_str::<SettlementRecord>(line).ok())
            .collect()
    }

    /// Append a `SettlementRecord` to the JSONL file (best-effort, non-fatal).
    pub fn append(&self, record: &SettlementRecord) {
        use std::io::Write;
        if let Ok(mut f) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.jsonl_path)
        {
            if let Ok(line) = serde_json::to_string(record) {
                let _ = writeln!(f, "{}", line);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settlement_manager::SettlementRecord;
    use tempfile::tempdir;

    fn make_record(goal_id: Option<&str>) -> SettlementRecord {
        SettlementRecord {
            record_id: uuid::Uuid::new_v4().to_string(),
            amount_ucr: 1000,
            recipient: "peer-1".into(),
            work_ref: "work-1".into(),
            rail: "none".into(),
            status: "internal_only".into(),
            at: "0".into(),
            goal_id: goal_id.map(|s| s.to_string()),
            trigger_chain_id: None,
        }
    }

    #[test]
    fn settlements_for_goal_returns_matching_records() {
        let dir = tempdir().unwrap();
        let reader = SettlementJournalReader::for_state_dir(dir.path());
        reader.append(&make_record(Some("goal-1")));
        reader.append(&make_record(Some("goal-2")));
        reader.append(&make_record(Some("goal-1")));

        let matches = reader.settlements_for_goal("goal-1");
        assert_eq!(matches.len(), 2);
        assert!(matches
            .iter()
            .all(|r| r.goal_id.as_deref() == Some("goal-1")));
    }

    #[test]
    fn missing_file_returns_empty_vec() {
        let dir = tempdir().unwrap();
        let reader = SettlementJournalReader::new(dir.path().join("nonexistent.jsonl"));
        assert!(reader.settlements_for_goal("any").is_empty());
    }
}
