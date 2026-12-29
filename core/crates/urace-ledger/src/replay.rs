//! Journal-driven replayability — reconstruct system state from a seq range.

use serde_json::Value;
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// Replays journal entries from a JSONL file by seq range.
pub struct JournalReplayer {
    path: PathBuf,
}

impl JournalReplayer {
    pub fn new(path: impl AsRef<Path>) -> Self {
        JournalReplayer {
            path: path.as_ref().to_owned(),
        }
    }

    /// Return all journal rows whose `seq` field is in `[from, to]`.
    /// Rows without a parseable `seq` are silently skipped.
    pub fn replay_range(&self, from: u64, to: u64) -> Vec<Value> {
        let Ok(file) = std::fs::File::open(&self.path) else {
            return vec![];
        };
        std::io::BufReader::new(file)
            .lines()
            .filter_map(|l| l.ok())
            .filter_map(|l| serde_json::from_str::<Value>(&l).ok())
            .filter(|v| {
                v.get("seq")
                    .and_then(|s| s.as_u64())
                    .map(|seq| seq >= from && seq <= to)
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Replay all entries from seq `from` to end of journal.
    pub fn replay_from(&self, from: u64) -> Vec<Value> {
        self.replay_range(from, u64::MAX)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;
    use tempfile::NamedTempFile;

    fn write_journal(rows: &[serde_json::Value]) -> NamedTempFile {
        let mut f = NamedTempFile::new().unwrap();
        for row in rows {
            writeln!(f, "{}", row).unwrap();
        }
        f
    }

    #[test]
    fn replay_range_returns_matching_rows() {
        let rows = vec![
            serde_json::json!({"seq": 0, "kind": "Init"}),
            serde_json::json!({"seq": 1, "kind": "CostRecord"}),
            serde_json::json!({"seq": 2, "kind": "CreditEntry"}),
            serde_json::json!({"seq": 3, "kind": "Settlement"}),
        ];
        let f = write_journal(&rows);
        let replayer = JournalReplayer::new(f.path());
        let result = replayer.replay_range(1, 2);
        assert_eq!(result.len(), 2);
        assert_eq!(result[0]["seq"], 1);
        assert_eq!(result[1]["seq"], 2);
    }

    #[test]
    fn replay_range_empty_file_returns_empty() {
        let f = write_journal(&[]);
        let replayer = JournalReplayer::new(f.path());
        assert!(replayer.replay_range(0, 100).is_empty());
    }

    #[test]
    fn replay_range_missing_file_returns_empty() {
        let replayer = JournalReplayer::new("/tmp/urace_nonexistent_journal_12345.jsonl");
        assert!(replayer.replay_range(0, 10).is_empty());
    }

    #[test]
    fn replay_from_returns_tail() {
        let rows = vec![
            serde_json::json!({"seq": 0}),
            serde_json::json!({"seq": 5}),
            serde_json::json!({"seq": 10}),
        ];
        let f = write_journal(&rows);
        let replayer = JournalReplayer::new(f.path());
        let result = replayer.replay_from(5);
        assert_eq!(result.len(), 2);
    }
}
