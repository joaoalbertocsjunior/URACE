//! N2 — FROST-Ed25519 threshold attestations.
//!
//! Each cross-verification verdict requires t-of-n peers to co-sign using FROST.
//! Attestations below threshold are rejected at gossip ingest.

use frost_ed25519 as frost;
use std::collections::BTreeMap;

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub enum Verdict {
    Accept,
    Reject { reason: String },
}

/// Threshold signing policy (t-of-n).
#[derive(Clone)]
pub struct ThresholdPolicy {
    /// Minimum co-signers required.
    pub threshold: u16,
    /// Total signer count.
    pub total: u16,
    /// Group public key.
    pub public_key: frost::keys::PublicKeyPackage,
}

/// An attestation co-signed by at least `threshold` peers.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SignedAttestation {
    pub claim_id: String,
    pub verdict: Verdict,
    /// Serialized FROST group signature (bytes).
    pub signature_bytes: Vec<u8>,
    /// Identifiers of the signers who contributed.
    pub signer_indices: Vec<u16>,
}

impl SignedAttestation {
    /// Verify the threshold signature against the claim payload.
    pub fn verify(&self, policy: &ThresholdPolicy) -> anyhow::Result<bool> {
        if self.signer_indices.len() < policy.threshold as usize {
            return Ok(false);
        }
        let payload = self.signing_payload();
        let sig = frost::Signature::deserialize(self.signature_bytes.as_slice())?;
        Ok(policy
            .public_key
            .verifying_key()
            .verify(&payload, &sig)
            .is_ok())
    }

    fn signing_payload(&self) -> Vec<u8> {
        let verdict_str = match &self.verdict {
            Verdict::Accept => "accept".to_string(),
            Verdict::Reject { reason } => format!("reject:{}", reason),
        };
        format!("{}:{}", self.claim_id, verdict_str).into_bytes()
    }
}

/// Manages a single FROST signing round.
pub struct SigningSession {
    policy: ThresholdPolicy,
    message: Vec<u8>,
    commitments: BTreeMap<frost::Identifier, frost::round1::SigningCommitments>,
}

impl SigningSession {
    pub fn start(policy: ThresholdPolicy, message: Vec<u8>) -> Self {
        Self {
            policy,
            message,
            commitments: BTreeMap::new(),
        }
    }

    pub fn add_commitment(
        &mut self,
        signer_id: frost::Identifier,
        commitment: frost::round1::SigningCommitments,
    ) {
        self.commitments.insert(signer_id, commitment);
    }

    /// Finalize the session by aggregating signature shares into a group signature.
    pub fn finalize(
        self,
        shares: BTreeMap<frost::Identifier, frost::round2::SignatureShare>,
    ) -> anyhow::Result<frost::Signature> {
        let signing_package = frost::SigningPackage::new(self.commitments, &self.message);
        let sig = frost::aggregate(&signing_package, &shares, &self.policy.public_key)?;
        Ok(sig)
    }
}

/// Helper: generate a test key package for a t-of-n threshold.
/// For tests only — uses trusted dealer key generation (not DKG).
#[cfg(any(test, feature = "p2p_integration_test"))]
pub fn test_keygen(
    threshold: u16,
    total: u16,
) -> anyhow::Result<(Vec<frost::keys::KeyPackage>, frost::keys::PublicKeyPackage)> {
    use rand::thread_rng;
    let (shares, pubkey) = frost::keys::generate_with_dealer(
        total,
        threshold,
        frost::keys::IdentifierList::Default,
        &mut thread_rng(),
    )?;
    let packages: Vec<frost::keys::KeyPackage> = shares
        .into_values()
        .map(|s| frost::keys::KeyPackage::try_from(s).map_err(|e| anyhow::anyhow!("{e}")))
        .collect::<anyhow::Result<_>>()?;
    Ok((packages, pubkey))
}

/// Sign a message with `threshold`-of-N signers using FROST. For test/integration use only.
///
/// Takes the first `policy.threshold` packages from `packages`.
/// Returns the aggregated group signature bytes (64 bytes, Ed25519).
#[cfg(any(test, feature = "p2p_integration_test"))]
pub fn test_sign(
    policy: &ThresholdPolicy,
    packages: &[frost::keys::KeyPackage],
    message: &[u8],
) -> anyhow::Result<Vec<u8>> {
    use rand::thread_rng;
    use std::collections::BTreeMap;

    let mut nonces_map = BTreeMap::new();
    let mut commitments_map = BTreeMap::new();
    for pkg in packages.iter().take(policy.threshold as usize) {
        let (nonces, commitments) = frost::round1::commit(pkg.signing_share(), &mut thread_rng());
        nonces_map.insert(*pkg.identifier(), nonces);
        commitments_map.insert(*pkg.identifier(), commitments);
    }

    let signing_package = frost::SigningPackage::new(commitments_map.clone(), message);
    let mut shares_map = BTreeMap::new();
    for pkg in packages.iter().take(policy.threshold as usize) {
        let nonce = nonces_map.remove(pkg.identifier()).unwrap();
        let share = frost::round2::sign(&signing_package, &nonce, pkg)?;
        shares_map.insert(*pkg.identifier(), share);
    }

    let sig = frost::aggregate(&signing_package, &shares_map, &policy.public_key)?;
    Ok(sig.serialize()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::thread_rng;

    fn do_sign(
        policy: &ThresholdPolicy,
        packages: &[frost::keys::KeyPackage],
        message: &[u8],
    ) -> anyhow::Result<frost::Signature> {
        // Round 1: each signer generates nonces + commitments
        let mut nonces_map = BTreeMap::new();
        let mut commitments_map = BTreeMap::new();
        for pkg in packages.iter().take(policy.threshold as usize) {
            let (nonces, commitments) =
                frost::round1::commit(pkg.signing_share(), &mut thread_rng());
            nonces_map.insert(*pkg.identifier(), nonces);
            commitments_map.insert(*pkg.identifier(), commitments);
        }

        // Round 2: generate shares
        let signing_package = frost::SigningPackage::new(commitments_map.clone(), message);
        let mut shares_map = BTreeMap::new();
        for pkg in packages.iter().take(policy.threshold as usize) {
            let nonce = nonces_map.remove(pkg.identifier()).unwrap();
            let share = frost::round2::sign(&signing_package, &nonce, pkg)?;
            shares_map.insert(*pkg.identifier(), share);
        }

        // Aggregate
        let sig = frost::aggregate(&signing_package, &shares_map, &policy.public_key)?;
        Ok(sig)
    }

    #[test]
    fn t_of_n_signature_verifies() {
        let (packages, pubkey) = test_keygen(2, 3).unwrap();
        let policy = ThresholdPolicy {
            threshold: 2,
            total: 3,
            public_key: pubkey,
        };
        let message = b"accept:claim-abc";
        let sig = do_sign(&policy, &packages, message).unwrap();
        assert!(policy
            .public_key
            .verifying_key()
            .verify(message, &sig)
            .is_ok());
    }

    #[test]
    fn below_threshold_signed_attestation_fails_verify() {
        let (_, pubkey) = test_keygen(2, 3).unwrap();
        let policy = ThresholdPolicy {
            threshold: 2,
            total: 3,
            public_key: pubkey,
        };
        let att = SignedAttestation {
            claim_id: "claim-1".into(),
            verdict: Verdict::Accept,
            signature_bytes: vec![0u8; 64],
            signer_indices: vec![0], // only 1 signer, threshold=2
        };
        let result = att.verify(&policy).unwrap();
        assert!(!result, "below-threshold attestation must not verify");
    }

    #[test]
    fn tampered_verdict_fails_verify() {
        let (packages, pubkey) = test_keygen(2, 3).unwrap();
        let policy = ThresholdPolicy {
            threshold: 2,
            total: 3,
            public_key: pubkey.clone(),
        };
        let message = b"claim-1:accept";
        let sig = do_sign(&policy, &packages, message).unwrap();
        // Now build attestation with tampered verdict (signature still from "accept")
        let att = SignedAttestation {
            claim_id: "claim-1".into(),
            verdict: Verdict::Reject {
                reason: "tampered".into(),
            }, // tampered
            signature_bytes: sig.serialize().expect("serialize FROST signature"),
            signer_indices: vec![0, 1],
        };
        let result = att.verify(&policy).unwrap();
        assert!(!result, "tampered verdict must fail verification");
    }
}
