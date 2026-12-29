//! Compliance audit log export from JSONL journals.

use serde_json::Value;
use std::io::BufRead;
use std::path::{Path, PathBuf};

/// Output format for audit exports.
pub enum AuditFormat {
    Json,
    Csv,
    Text,
}

/// Exports journal entries in a time/seq range as a compliance audit log.
pub struct AuditExporter {
    path: PathBuf,
}

impl AuditExporter {
    pub fn new(path: impl AsRef<Path>) -> Self {
        AuditExporter {
            path: path.as_ref().to_owned(),
        }
    }

    /// Export rows with `seq` in `[from, to]` in the requested format.
    pub fn export(&self, from: u64, to: u64, format: AuditFormat) -> String {
        let rows = self.read_range(from, to);
        match format {
            AuditFormat::Json => self.to_json(&rows),
            AuditFormat::Csv => self.to_csv(&rows),
            AuditFormat::Text => self.to_text(&rows),
        }
    }

    fn read_range(&self, from: u64, to: u64) -> Vec<Value> {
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

    fn to_json(&self, rows: &[Value]) -> String {
        serde_json::to_string_pretty(rows).unwrap_or_else(|_| "[]".into())
    }

    fn to_csv(&self, rows: &[Value]) -> String {
        let mut out = String::from("seq,kind,ts\n");
        for row in rows {
            let seq = row.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
            let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("");
            let ts = row.get("ts").and_then(|v| v.as_u64()).unwrap_or(0);
            out.push_str(&format!("{},{},{}\n", seq, kind, ts));
        }
        out
    }

    fn to_text(&self, rows: &[Value]) -> String {
        rows.iter()
            .map(|row| {
                let seq = row.get("seq").and_then(|v| v.as_u64()).unwrap_or(0);
                let kind = row.get("kind").and_then(|v| v.as_str()).unwrap_or("?");
                format!("[{}] {}", seq, kind)
            })
            .collect::<Vec<_>>()
            .join("\n")
    }
}
