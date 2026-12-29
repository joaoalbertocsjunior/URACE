//! N4 — Federated RagIndex queries over libp2p request/response.
//!
//! An authenticated top-k query. Responders return teasers (≤200 bytes of body).
//! Full retrieval requires a second paid call. k is capped at 50.

/// Signed query from a requesting peer.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RagQuery {
    pub query_text: String,
    /// Requested top-k (capped at MAX_K on the responder side).
    pub k: usize,
    /// Caller's budget ceiling in UCR base units.
    pub max_cost_ucr_units: u64,
    /// Ed25519 signature over (query_text, k, max_cost_ucr_units) bytes.
    pub signature: Vec<u8>,
    /// Serialized public key of the signer (for verification).
    pub signer_public_key_bytes: Vec<u8>,
}

/// Response from a serving peer.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct RagResponse {
    pub entries: Vec<FederatedRagEntry>,
    /// Price charged to the querying peer in UCR base units.
    pub price_ucr_units: u64,
}

/// A single matched entry — teaser only, full body behind payment.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FederatedRagEntry {
    pub claim_id: String,
    pub source_peer: String,
    pub similarity: f32,
    /// Teaser: at most MAX_TEASER_BYTES of the source body.
    pub summary: String,
    pub provenance_hash: String,
}

/// Maximum k per query.
pub const MAX_K: usize = 50;
/// Maximum teaser bytes.
pub const MAX_TEASER_BYTES: usize = 200;

/// Trait for providing top-k results on the serving side.
pub trait FederatedRagHandler: Send + Sync {
    fn top_k(&self, q: &RagQuery) -> anyhow::Result<RagResponse>;
}

/// No-op handler that always returns empty results.
pub struct EmptyRagHandler;
impl FederatedRagHandler for EmptyRagHandler {
    fn top_k(&self, _q: &RagQuery) -> anyhow::Result<RagResponse> {
        Ok(RagResponse {
            entries: vec![],
            price_ucr_units: 0,
        })
    }
}

/// Configuration for federated RAG.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct FederatedRagConfig {
    /// Maximum queries per peer per epoch.
    pub max_queries_per_peer_per_epoch: u32,
    /// Price per query in UCR base units.
    pub price_per_query_units: u64,
}

impl Default for FederatedRagConfig {
    fn default() -> Self {
        Self {
            max_queries_per_peer_per_epoch: 100,
            price_per_query_units: 1_000,
        }
    }
}

/// Validates an incoming query on the responder side.
pub fn validate_query(q: &RagQuery) -> anyhow::Result<()> {
    anyhow::ensure!(!q.query_text.is_empty(), "query_text must not be empty");
    anyhow::ensure!(q.k > 0 && q.k <= MAX_K, "k must be in [1, {}]", MAX_K);
    // Verify Ed25519 signature
    let pk_bytes: [u8; 32] = q
        .signer_public_key_bytes
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid public key length"))?;
    let pk = ed25519_dalek::VerifyingKey::from_bytes(&pk_bytes)?;
    let sig_bytes: [u8; 64] = q
        .signature
        .as_slice()
        .try_into()
        .map_err(|_| anyhow::anyhow!("invalid signature length"))?;
    let sig = ed25519_dalek::Signature::from_bytes(&sig_bytes);
    let payload = query_signing_payload(&q.query_text, q.k, q.max_cost_ucr_units);
    pk.verify_strict(&payload, &sig)
        .map_err(|e| anyhow::anyhow!("signature invalid: {e}"))?;
    Ok(())
}

/// Build the canonical payload to sign/verify for a query.
pub fn query_signing_payload(query_text: &str, k: usize, max_cost: u64) -> Vec<u8> {
    format!("{}:{}:{}", query_text, k, max_cost).into_bytes()
}

/// Cap teaser to MAX_TEASER_BYTES.
pub fn teaser(body: &str) -> String {
    body.chars().take(MAX_TEASER_BYTES).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::{Signer, SigningKey};
    use rand::rngs::OsRng;

    fn make_signed_query(text: &str, k: usize) -> RagQuery {
        let sk = SigningKey::generate(&mut OsRng);
        let payload = query_signing_payload(text, k, 10_000);
        let sig = sk.sign(&payload);
        RagQuery {
            query_text: text.to_string(),
            k,
            max_cost_ucr_units: 10_000,
            signature: sig.to_bytes().to_vec(),
            signer_public_key_bytes: sk.verifying_key().to_bytes().to_vec(),
        }
    }

    #[test]
    fn valid_signature_passes_validation() {
        let q = make_signed_query("find caching improvements", 5);
        assert!(validate_query(&q).is_ok());
    }

    #[test]
    fn invalid_signature_rejected() {
        let mut q = make_signed_query("find improvements", 5);
        q.signature[0] ^= 0xFF; // tamper
        assert!(validate_query(&q).is_err());
    }

    #[test]
    fn k_above_max_rejected() {
        let sk = SigningKey::generate(&mut OsRng);
        let q = RagQuery {
            query_text: "test".into(),
            k: MAX_K + 1,
            max_cost_ucr_units: 100,
            signature: vec![0u8; 64],
            signer_public_key_bytes: sk.verifying_key().to_bytes().to_vec(),
        };
        // k validation fails before sig check
        assert!(validate_query(&q).is_err());
    }

    #[test]
    fn teaser_caps_at_max_bytes() {
        let long = "x".repeat(500);
        let t = teaser(&long);
        assert_eq!(t.len(), MAX_TEASER_BYTES);
    }

    #[test]
    fn empty_rag_handler_returns_empty() {
        let h = EmptyRagHandler;
        let q = make_signed_query("test", 5);
        let resp = h.top_k(&q).unwrap();
        assert!(resp.entries.is_empty());
    }
}
