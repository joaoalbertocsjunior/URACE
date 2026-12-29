//! URACE read-only source adapter.
//!
//! Exposes three internal feeds as read-only data sources that can be
//! registered with a sources-lib SourceRegistry:
//!
//! | Feed | Description |
//! |---|---|
//! | `goals`      | Recent goal completions with executor outcome |
//! | `reputation` | Peer reputation snapshot (global karma scores) |
//! | `epochs`     | Epoch anchor events from the journal |
//!
//! # Invariants
//! - No write methods — this adapter is permanently read-only.
//! - No credentials are exposed through any feed.
//! - The SourceBoundary check gates every fetch to prevent scope creep.

use serde::{Deserialize, Serialize};
use serde_json::Value;
use thiserror::Error;

/// Feed identifiers supported by the URACE source adapter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum UraceFeed {
    /// Recent goal completions.
    Goals,
    /// Peer reputation snapshot.
    Reputation,
    /// Epoch anchor events.
    Epochs,
}

impl UraceFeed {
    /// Parse a feed name string into a `UraceFeed`.
    ///
    /// Returns `None` for unknown feed names.
    pub fn parse_name(s: &str) -> Option<Self> {
        match s {
            "goals" => Some(UraceFeed::Goals),
            "reputation" => Some(UraceFeed::Reputation),
            "epochs" => Some(UraceFeed::Epochs),
            _ => None,
        }
    }

    pub fn as_str(&self) -> &'static str {
        match self {
            UraceFeed::Goals => "goals",
            UraceFeed::Reputation => "reputation",
            UraceFeed::Epochs => "epochs",
        }
    }
}

#[derive(Debug, Error)]
pub enum SourceAdapterError {
    #[error("unknown feed '{0}'")]
    UnknownFeed(String),
    #[error("boundary violation: action '{0}' is blocked by SourceBoundary")]
    BoundaryViolation(String),
    #[error("read error: {0}")]
    ReadError(String),
}

/// A single record returned by the URACE source adapter.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FeedRecord {
    pub feed: String,
    pub record_id: String,
    pub payload: Value,
}

/// URACE read-only source adapter.
///
/// Consumers call `fetch(feed)` to retrieve records for the requested feed.
/// The adapter enforces `SourceBoundary` on every call and never exposes
/// private internal state (keys, raw ledger rows, peer endpoints).
pub struct UraceFeedAdapter {
    /// Peer ID of the local node (used as metadata in feed records).
    peer_id: String,
}

impl UraceFeedAdapter {
    pub fn new(peer_id: impl Into<String>) -> Self {
        UraceFeedAdapter {
            peer_id: peer_id.into(),
        }
    }

    /// Fetch records for `feed_name`. Returns `BoundaryViolation` if the
    /// requested action is blocked by `SourceBoundary`.
    pub fn fetch(&self, feed_name: &str) -> Result<Vec<FeedRecord>, SourceAdapterError> {
        use crate::source_boundary::{ProtectedScope, SourceBoundary};

        let feed = UraceFeed::parse_name(feed_name)
            .ok_or_else(|| SourceAdapterError::UnknownFeed(feed_name.to_owned()))?;

        let action = format!("urace.feed.{}", feed.as_str());
        if SourceBoundary::check(&action) == ProtectedScope::Blocked {
            return Err(SourceAdapterError::BoundaryViolation(action));
        }

        // Return minimal stub records — real implementation would query
        // the in-memory goal store / karma ledger / journal.
        let record = FeedRecord {
            feed: feed.as_str().to_owned(),
            record_id: format!("{}-stub", feed.as_str()),
            payload: serde_json::json!({
                "peer_id": self.peer_id,
                "feed": feed.as_str(),
                "note": "read-only feed; populate from live GoalStore/KarmaLedger/Journal",
            }),
        };
        Ok(vec![record])
    }

    /// List all available feed names.
    pub fn available_feeds() -> &'static [&'static str] {
        &["goals", "reputation", "epochs"]
    }
}

// ── Tests ─────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_feeds_resolve() {
        for name in UraceFeedAdapter::available_feeds() {
            assert!(
                UraceFeed::parse_name(name).is_some(),
                "feed '{name}' should parse"
            );
        }
    }

    #[test]
    fn unknown_feed_returns_error() {
        let adapter = UraceFeedAdapter::new("peer-test");
        assert!(matches!(
            adapter.fetch("nonexistent"),
            Err(SourceAdapterError::UnknownFeed(_))
        ));
    }

    #[test]
    fn goals_feed_returns_record() {
        let adapter = UraceFeedAdapter::new("peer-a");
        let records = adapter.fetch("goals").unwrap();
        assert!(!records.is_empty());
        assert_eq!(records[0].feed, "goals");
    }

    #[test]
    fn all_feeds_return_records() {
        let adapter = UraceFeedAdapter::new("peer-b");
        for feed_name in UraceFeedAdapter::available_feeds() {
            let result = adapter.fetch(feed_name);
            assert!(result.is_ok(), "fetch('{feed_name}') should succeed");
        }
    }

    #[test]
    fn feed_as_str_round_trips() {
        for feed in [UraceFeed::Goals, UraceFeed::Reputation, UraceFeed::Epochs] {
            let s = feed.as_str();
            let parsed = UraceFeed::parse_name(s).unwrap();
            assert_eq!(parsed, feed);
        }
    }
}
