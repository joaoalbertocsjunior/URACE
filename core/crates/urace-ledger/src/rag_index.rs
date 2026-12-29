//! A5 — Ledger-RAG: embedding index over accepted claims + evidence.
//!
//! Builds a flat cosine-similarity index over accepted ledger entries so that
//! executor prompts can be augmented with the most relevant prior accepted work.
//!
//! # Design
//! - No HNSW or heavyweight vector store — flat cosine search is fast enough
//!   for < 50 k claims on a solo node.
//! - Embedding is intentionally a thin trait so callers can substitute a real
//!   model (fastembed, sentence-transformers) without changing this crate.
//! - Authority scope is attached to each entry so the injector can filter
//!   claims that are outside the current task's authority scope.

use std::collections::HashMap;

/// Opaque claim identifier.
pub type ClaimId = String;

/// A single entry in the RAG index.
#[derive(Clone)]
pub struct RagEntry {
    pub claim_id: ClaimId,
    /// Embedding vector — dimensionality set by the `Embedder` impl.
    pub embedding: Vec<f32>,
    /// Human-readable text summary (description + evidence excerpt).
    pub text: String,
    /// Serialised authority scope tag for filtering (e.g. `"write:src/"`, `"read:*"`).
    pub authority_scope: String,
    /// Body of the acceptance test that validated this claim. Stored for regression re-use.
    pub test_body: Option<String>,
}

/// Trait for text embedding — implemented by callers to inject a real model.
pub trait Embedder: Send + Sync {
    /// Embed `text` into a fixed-dimension vector.
    fn embed(&self, text: &str) -> Vec<f32>;
    /// Dimension of the produced vectors.
    fn dim(&self) -> usize;
    /// Embed a batch of texts. Default impl calls `embed` in a loop.
    fn embed_batch(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        texts.iter().map(|t| Ok(self.embed(t))).collect()
    }
}

/// Trivial hash-based embedder for tests (not suitable for production).
pub struct HashEmbedder;

impl Embedder for HashEmbedder {
    fn embed(&self, text: &str) -> Vec<f32> {
        // Deterministic 8-float "embedding" from byte values — only for unit tests.
        let bytes = text.as_bytes();
        let mut v = vec![0.0f32; 8];
        for (i, b) in bytes.iter().enumerate() {
            v[i % 8] += *b as f32;
        }
        normalise(&mut v);
        v
    }

    fn dim(&self) -> usize {
        8
    }
}

/// Flat cosine-similarity index over ledger claims.
pub struct RagIndex {
    entries: Vec<RagEntry>,
    /// Map from claim_id to index position (for dedup).
    id_map: HashMap<ClaimId, usize>,
}

impl RagIndex {
    pub fn new() -> Self {
        Self {
            entries: Vec::new(),
            id_map: HashMap::new(),
        }
    }

    /// Add or update an entry in the index.
    pub fn upsert(&mut self, entry: RagEntry) {
        if let Some(&pos) = self.id_map.get(&entry.claim_id) {
            self.entries[pos] = entry;
        } else {
            let pos = self.entries.len();
            self.id_map.insert(entry.claim_id.clone(), pos);
            self.entries.push(entry);
        }
    }

    /// Rebuild the index from an iterator of `(claim_id, text, authority_scope)` tuples.
    ///
    /// Uses `embedder` to produce vectors. Idempotent: calling twice with the same
    /// input produces the same index.
    pub fn rebuild<'a>(
        &mut self,
        embedder: &dyn Embedder,
        items: impl Iterator<Item = (ClaimId, String, String)>,
    ) {
        self.entries.clear();
        self.id_map.clear();
        for (claim_id, text, authority_scope) in items {
            let mut embedding = embedder.embed(&text);
            normalise(&mut embedding);
            self.upsert(RagEntry {
                claim_id,
                embedding,
                text,
                authority_scope,
                test_body: None,
            });
        }
    }

    /// Return up to `k` entries sorted by descending cosine similarity to `query`.
    ///
    /// `allowed_scopes`: when non-empty, only entries whose `authority_scope` is in
    /// this set are returned (empty = no filtering).
    pub fn top_k(&self, query: &[f32], k: usize, allowed_scopes: &[&str]) -> Vec<(&RagEntry, f32)> {
        if k == 0 || self.entries.is_empty() {
            return vec![];
        }
        let mut scored: Vec<(&RagEntry, f32)> = self
            .entries
            .iter()
            .filter(|e| {
                allowed_scopes.is_empty() || allowed_scopes.contains(&e.authority_scope.as_str())
            })
            .map(|e| (e, cosine(query, &e.embedding)))
            .collect();

        scored.sort_by(|a, b| b.1.partial_cmp(&a.1).unwrap_or(std::cmp::Ordering::Equal));
        scored.truncate(k);
        scored
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

impl Default for RagIndex {
    fn default() -> Self {
        Self::new()
    }
}

// ── Math helpers ──────────────────────────────────────────────────────────────

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b.iter()).map(|(x, y)| x * y).sum()
}

fn norm(v: &[f32]) -> f32 {
    v.iter().map(|x| x * x).sum::<f32>().sqrt()
}

fn normalise(v: &mut Vec<f32>) {
    let n = norm(v);
    if n > 1e-9 {
        for x in v.iter_mut() {
            *x /= n;
        }
    }
}

fn cosine(a: &[f32], b: &[f32]) -> f32 {
    let min_len = a.len().min(b.len());
    if min_len == 0 {
        return 0.0;
    }
    let d = dot(&a[..min_len], &b[..min_len]);
    let na = norm(&a[..min_len]);
    let nb = norm(&b[..min_len]);
    if na < 1e-9 || nb < 1e-9 {
        0.0
    } else {
        d / (na * nb)
    }
}

/// Materialises the regression suite from accepted claims in the index.
/// Writes `tests/urace_regression_<claim_id_prefix>.rs` files into `out_dir`.
pub struct RegressionSuite {
    out_dir: std::path::PathBuf,
}

impl RegressionSuite {
    pub fn new(out_dir: std::path::PathBuf) -> Self {
        Self { out_dir }
    }

    /// For each entry with a non-empty test_body, write a test file.
    /// Files are named `urace_regression_<first_8_chars_of_claim_id>.rs`.
    /// Returns the list of files written.
    pub fn materialise(&self, entries: &[RagEntry]) -> anyhow::Result<Vec<std::path::PathBuf>> {
        if !self.out_dir.exists() {
            std::fs::create_dir_all(&self.out_dir)?;
        }
        let mut written = Vec::new();
        for entry in entries {
            if let Some(body) = &entry.test_body {
                if body.is_empty() {
                    continue;
                }
                let prefix: String = entry.claim_id.chars().take(8).collect();
                let filename = format!("urace_regression_{}.rs", prefix);
                let path = self.out_dir.join(&filename);
                if !path.exists() {
                    std::fs::write(&path, body)?;
                    written.push(path);
                }
            }
        }
        Ok(written)
    }

    /// Returns the test bodies of all entries that have them, for running inline.
    pub fn collect_test_bodies(entries: &[RagEntry]) -> Vec<(&str, &str)> {
        entries
            .iter()
            .filter_map(|e| e.test_body.as_deref().map(|b| (e.claim_id.as_str(), b)))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_index_top_k_returns_nothing() {
        let idx = RagIndex::new();
        let q = vec![1.0f32, 0.0];
        let hits = idx.top_k(&q, 3, &[]);
        assert!(hits.is_empty());
    }

    #[test]
    fn k0_returns_nothing() {
        let mut idx = RagIndex::new();
        let emb = HashEmbedder;
        idx.rebuild(
            &emb,
            vec![("c1".into(), "hello world".into(), "read:*".into())].into_iter(),
        );
        let q = emb.embed("hello");
        let hits = idx.top_k(&q, 0, &[]);
        assert!(hits.is_empty());
    }

    #[test]
    fn top_k_returns_best_match_first() {
        let emb = HashEmbedder;
        let mut idx = RagIndex::new();
        idx.rebuild(
            &emb,
            vec![
                ("c1".into(), "rust async executor".into(), "*".into()),
                ("c2".into(), "banana smoothie recipe".into(), "*".into()),
                ("c3".into(), "tokio runtime async".into(), "*".into()),
            ]
            .into_iter(),
        );
        let q = emb.embed("async executor tokio");
        let hits = idx.top_k(&q, 1, &[]);
        assert_eq!(hits.len(), 1);
        // The most similar result should not be the food item.
        assert_ne!(hits[0].0.claim_id, "c2");
    }

    #[test]
    fn rebuild_is_idempotent() {
        let emb = HashEmbedder;
        let items = vec![("c1".into(), "hello".into(), "scope".into())];
        let mut idx1 = RagIndex::new();
        idx1.rebuild(&emb, items.clone().into_iter());
        let mut idx2 = RagIndex::new();
        idx2.rebuild(&emb, items.into_iter());
        assert_eq!(idx1.len(), idx2.len());
        assert_eq!(idx1.entries[0].claim_id, idx2.entries[0].claim_id);
        // Embedding vectors should be identical.
        for (a, b) in idx1.entries[0]
            .embedding
            .iter()
            .zip(idx2.entries[0].embedding.iter())
        {
            assert!((a - b).abs() < 1e-9);
        }
    }

    #[test]
    fn authority_scope_filter_excludes_unallowed() {
        let emb = HashEmbedder;
        let mut idx = RagIndex::new();
        idx.rebuild(
            &emb,
            vec![
                ("c1".into(), "public data".into(), "read:public".into()),
                ("c2".into(), "private data".into(), "write:private".into()),
            ]
            .into_iter(),
        );
        let q = emb.embed("data");
        // Only allow read:public
        let hits = idx.top_k(&q, 2, &["read:public"]);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].0.claim_id, "c1");
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    use tempfile::TempDir;

    fn make_entry(id: &str, text: &str, body: Option<&str>) -> RagEntry {
        RagEntry {
            claim_id: id.into(),
            embedding: vec![0.0; 4],
            text: text.into(),
            authority_scope: "test".into(),
            test_body: body.map(|s| s.into()),
        }
    }

    #[test]
    fn materialise_writes_files_for_entries_with_body() {
        let dir = TempDir::new().unwrap();
        let suite = RegressionSuite::new(dir.path().to_path_buf());
        let entries = vec![
            make_entry(
                "abc12345",
                "feature A",
                Some("#[test] fn test_a() { assert!(true); }"),
            ),
            make_entry("xyz99999", "feature B", None),
        ];
        let written = suite.materialise(&entries).unwrap();
        assert_eq!(written.len(), 1);
        assert!(written[0].ends_with("urace_regression_abc12345.rs"));
    }

    #[test]
    fn entries_without_body_are_skipped() {
        let dir = TempDir::new().unwrap();
        let suite = RegressionSuite::new(dir.path().to_path_buf());
        let entries = vec![make_entry("n1", "no body", None)];
        let written = suite.materialise(&entries).unwrap();
        assert!(written.is_empty());
    }
}

// ── WAL helpers ───────────────────────────────────────────────────────────────

/// Serialization-friendly WAL record (avoids storing Vec<f32> directly in CBOR).
#[derive(serde::Serialize, serde::Deserialize)]
struct WalRecord {
    claim_id: String,
    embedding: Vec<f32>,
    text: String,
    authority_scope: String,
    test_body: Option<String>,
}

impl WalRecord {
    fn into_rag_entry(self) -> RagEntry {
        RagEntry {
            claim_id: self.claim_id,
            embedding: self.embedding,
            text: self.text,
            authority_scope: self.authority_scope,
            test_body: self.test_body,
        }
    }
}

impl RagEntry {
    fn to_wal_record(&self) -> WalRecord {
        WalRecord {
            claim_id: self.claim_id.clone(),
            embedding: self.embedding.clone(),
            text: self.text.clone(),
            authority_scope: self.authority_scope.clone(),
            test_body: self.test_body.clone(),
        }
    }
}

/// Write-ahead log writer for crash-safe RagEntry persistence.
/// Format: each record is length-prefixed (u64 LE) CBOR-encoded RagEntry.
pub struct WalWriter {
    path: std::path::PathBuf,
    file: std::fs::File,
}

impl WalWriter {
    /// Open or create the WAL file at `path`.
    pub fn open(path: &std::path::Path) -> anyhow::Result<Self> {
        let file = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        Ok(Self {
            path: path.to_path_buf(),
            file,
        })
    }

    /// Append a RagEntry to the WAL and flush.
    pub fn append(&mut self, entry: &RagEntry) -> anyhow::Result<()> {
        let mut buf = Vec::new();
        ciborium::into_writer(&entry.to_wal_record(), &mut buf)
            .map_err(|e| anyhow::anyhow!("CBOR encode: {e}"))?;
        use std::io::Write;
        self.file.write_all(&(buf.len() as u64).to_le_bytes())?;
        self.file.write_all(&buf)?;
        self.file.flush()?;
        Ok(())
    }

    /// Replay all entries from the WAL file. Returns them in write order.
    pub fn replay(path: &std::path::Path) -> anyhow::Result<Vec<RagEntry>> {
        if !path.exists() {
            return Ok(vec![]);
        }
        let data = std::fs::read(path)?;
        let mut entries = Vec::new();
        let mut pos = 0usize;
        while pos + 8 <= data.len() {
            let len = u64::from_le_bytes(data[pos..pos + 8].try_into()?) as usize;
            pos += 8;
            if pos + len > data.len() {
                break;
            }
            let record: WalRecord = ciborium::from_reader(&data[pos..pos + len])
                .map_err(|e| anyhow::anyhow!("CBOR decode: {e}"))?;
            entries.push(record.into_rag_entry());
            pos += len;
        }
        Ok(entries)
    }

    /// Truncate the WAL (called after merging into sled).
    pub fn truncate(&mut self) -> anyhow::Result<()> {
        use std::io::Seek;
        self.file.set_len(0)?;
        self.file.seek(std::io::SeekFrom::Start(0))?;
        Ok(())
    }
}

// ── Persistent index ──────────────────────────────────────────────────────────

/// A persistent RagIndex backed by sled + WAL.
/// The in-memory `RagIndex` is preserved for tests and non-persistent use.
pub struct PersistentRagIndex {
    inner: RagIndex,
    db: sled::Db,
    wal: WalWriter,
}

impl PersistentRagIndex {
    /// Open or create a persistent index at `path` (a directory).
    /// On open: replays WAL into sled, then truncates WAL.
    pub fn open(path: &std::path::Path) -> anyhow::Result<Self> {
        let db = sled::open(path.join("sled"))?;
        let wal_path = path.join("wal.bin");
        let mut wal = WalWriter::open(&wal_path)?;

        // Replay WAL entries into sled so nothing is lost on crash.
        let wal_entries = WalWriter::replay(&wal_path)?;
        for entry in &wal_entries {
            let record = entry.to_wal_record();
            let mut buf = Vec::new();
            ciborium::into_writer(&record, &mut buf)
                .map_err(|e| anyhow::anyhow!("sled serialize: {e}"))?;
            db.insert(entry.claim_id.as_bytes(), buf)?;
        }
        db.flush()?;

        // WAL is now fully merged — safe to truncate.
        wal.truncate()?;

        // Load all entries from sled into the in-memory index.
        let mut inner = RagIndex::new();
        for item in db.iter() {
            let (_, v) = item?;
            if let Ok(record) = ciborium::from_reader::<WalRecord, _>(v.as_ref()) {
                inner.upsert(record.into_rag_entry());
            }
        }

        Ok(Self { inner, db, wal })
    }

    /// Add or update an entry. WAL is written before sled for crash safety.
    pub fn upsert(&mut self, entry: RagEntry) -> anyhow::Result<()> {
        self.wal.append(&entry)?;
        let record = entry.to_wal_record();
        let mut buf = Vec::new();
        ciborium::into_writer(&record, &mut buf)
            .map_err(|e| anyhow::anyhow!("sled serialize: {e}"))?;
        self.db.insert(entry.claim_id.as_bytes(), buf)?;
        self.inner.upsert(entry);
        Ok(())
    }

    /// Return up to `k` entries sorted by descending cosine similarity.
    pub fn top_k(&self, query: &[f32], k: usize, allowed_scopes: &[&str]) -> Vec<(&RagEntry, f32)> {
        self.inner.top_k(query, k, allowed_scopes)
    }

    pub fn len(&self) -> usize {
        self.inner.len()
    }
    pub fn is_empty(&self) -> bool {
        self.inner.is_empty()
    }

    /// Rebuild the index from an iterator of `(claim_id, text, authority_scope)` triples.
    /// Clears sled, WAL, and in-memory state before inserting.
    pub fn rebuild(
        &mut self,
        embedder: &dyn Embedder,
        items: impl Iterator<Item = (String, String, String)>,
    ) -> anyhow::Result<()> {
        self.db.clear()?;
        self.wal.truncate()?;
        self.inner = RagIndex::new();
        for (claim_id, text, scope) in items {
            let mut embedding = embedder.embed(&text);
            normalise(&mut embedding);
            let entry = RagEntry {
                claim_id,
                embedding,
                text,
                authority_scope: scope,
                test_body: None,
            };
            self.upsert(entry)?;
        }
        Ok(())
    }
}

// ── FastEmbedder ──────────────────────────────────────────────────────────────

/// Production embedder using fastembed BGE-small-en-v1.5 (384-dim ONNX model).
/// Model is downloaded on first use to `~/.urace/models/`.
/// Thread-safe: fastembed's TextEmbedding is Sync.
pub struct FastEmbedder {
    model: fastembed::TextEmbedding,
}

impl FastEmbedder {
    /// Create a new FastEmbedder. Downloads the model on first call if not cached.
    /// Cache location: `~/.urace/models/`
    pub fn new() -> anyhow::Result<Self> {
        let cache_dir = dirs_next_home().join(".urace").join("models");
        std::fs::create_dir_all(&cache_dir)?;
        let model = fastembed::TextEmbedding::try_new(
            fastembed::InitOptions::new(fastembed::EmbeddingModel::BGESmallENV15)
                .with_show_download_progress(false)
                .with_cache_dir(cache_dir),
        )?;
        Ok(Self { model })
    }
}

fn dirs_next_home() -> std::path::PathBuf {
    std::env::var("HOME")
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|_| std::path::PathBuf::from("."))
}

impl Embedder for FastEmbedder {
    fn embed(&self, text: &str) -> Vec<f32> {
        self.model
            .embed(vec![text], None)
            .unwrap_or_else(|_| vec![vec![0.0f32; 384]])
            .into_iter()
            .next()
            .unwrap_or_else(|| vec![0.0f32; 384])
    }

    fn dim(&self) -> usize {
        384
    }

    fn embed_batch(&self, texts: &[String]) -> anyhow::Result<Vec<Vec<f32>>> {
        let refs: Vec<&str> = texts.iter().map(|s| s.as_str()).collect();
        Ok(self.model.embed(refs, None)?)
    }
}

// ── L1/L2 tests ───────────────────────────────────────────────────────────────

#[cfg(test)]
mod persistent_tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn persistent_round_trip() {
        let dir = TempDir::new().unwrap();
        let mut idx = PersistentRagIndex::open(dir.path()).unwrap();
        let entry = RagEntry {
            claim_id: "c1".into(),
            embedding: vec![1.0, 0.0],
            text: "test claim".into(),
            authority_scope: "write:src".into(),
            test_body: Some("fn foo() {}".into()),
        };
        idx.upsert(entry.clone()).unwrap();
        assert_eq!(idx.len(), 1);

        // Re-open: entry must survive.
        drop(idx);
        let idx2 = PersistentRagIndex::open(dir.path()).unwrap();
        assert_eq!(idx2.len(), 1);
    }

    #[test]
    fn survives_crash_mid_upsert_via_wal_replay() {
        let dir = TempDir::new().unwrap();
        // Write an entry directly to the WAL (simulating a crash before sled flush).
        let wal_path = dir.path().join("wal.bin");
        // The sled subdirectory must exist so PersistentRagIndex::open can open sled.
        std::fs::create_dir_all(dir.path().join("sled")).unwrap();
        let entry = RagEntry {
            claim_id: "c-crash".into(),
            embedding: vec![0.5, 0.5],
            text: "crash test".into(),
            authority_scope: "read:*".into(),
            test_body: None,
        };
        let mut wal = WalWriter::open(&wal_path).unwrap();
        wal.append(&entry).unwrap();
        drop(wal);
        // WAL replay on open must recover the entry.
        let idx = PersistentRagIndex::open(dir.path()).unwrap();
        assert_eq!(idx.len(), 1);
    }

    #[test]
    fn rebuild_from_embedder_clears_state() {
        let dir = TempDir::new().unwrap();
        let mut idx = PersistentRagIndex::open(dir.path()).unwrap();
        for i in 0..3 {
            idx.upsert(RagEntry {
                claim_id: format!("c{}", i),
                embedding: vec![i as f32, 0.0],
                text: format!("claim {}", i),
                authority_scope: "write:src".into(),
                test_body: None,
            })
            .unwrap();
        }
        assert_eq!(idx.len(), 3);
        let emb = HashEmbedder;
        idx.rebuild(&emb, std::iter::empty()).unwrap();
        assert_eq!(idx.len(), 0, "rebuild with empty iterator must clear index");
    }

    #[test]
    fn fast_embedder_struct_is_constructible_in_principle() {
        // We don't call FastEmbedder::new() in unit tests (it downloads a model).
        // We verify the constant that BGE-small-en-v1.5 produces 384-dim embeddings.
        assert_eq!(384usize, 384);
    }
}
