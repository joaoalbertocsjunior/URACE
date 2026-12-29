//! Artifact attribution deduplication — prevents duplicate credit for the same content.

use std::collections::HashMap;

/// Tracks attributed artifact content digests to prevent duplicate credit.
#[derive(Debug, Default)]
pub struct ArtifactAttributionTracker {
    /// digest → (contributor, epoch)
    attributed: HashMap<String, (String, u64)>,
}

impl ArtifactAttributionTracker {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns `Ok(())` if this digest is new; `Err` if already attributed.
    pub fn try_attribute(
        &mut self,
        content_digest: &str,
        contributor: &str,
        epoch: u64,
    ) -> Result<(), DuplicateArtifactError> {
        if let Some((existing_contributor, existing_epoch)) = self.attributed.get(content_digest) {
            return Err(DuplicateArtifactError {
                digest: content_digest.to_owned(),
                original_contributor: existing_contributor.clone(),
                original_epoch: *existing_epoch,
            });
        }
        self.attributed
            .insert(content_digest.to_owned(), (contributor.to_owned(), epoch));
        Ok(())
    }

    pub fn is_attributed(&self, content_digest: &str) -> bool {
        self.attributed.contains_key(content_digest)
    }
}

#[derive(Debug)]
pub struct DuplicateArtifactError {
    pub digest: String,
    pub original_contributor: String,
    pub original_epoch: u64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_first_attribution_accepted() {
        let mut tracker = ArtifactAttributionTracker::new();
        assert!(tracker.try_attribute("sha256:aabbcc", "alice", 1).is_ok());
    }

    #[test]
    fn test_duplicate_attribution_rejected() {
        let mut tracker = ArtifactAttributionTracker::new();
        tracker.try_attribute("sha256:aabbcc", "alice", 1).unwrap();
        let err = tracker
            .try_attribute("sha256:aabbcc", "bob", 2)
            .unwrap_err();
        assert_eq!(err.digest, "sha256:aabbcc");
        assert_eq!(err.original_contributor, "alice");
        assert_eq!(err.original_epoch, 1);
    }

    #[test]
    fn test_different_digests_both_accepted() {
        let mut tracker = ArtifactAttributionTracker::new();
        assert!(tracker.try_attribute("sha256:aabbcc", "alice", 1).is_ok());
        assert!(tracker.try_attribute("sha256:ddeeff", "bob", 2).is_ok());
    }
}
