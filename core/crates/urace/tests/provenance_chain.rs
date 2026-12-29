//! Provenance chain proof tests (Cycle 34 — Sprint 254).

use urace_adapters::{
    AttestationGenerator, SignedAttestation, SigstoreVerifier, VerificationResult,
};

#[test]
fn attestation_generator_produces_valid_json() {
    let att =
        AttestationGenerator::generate("work-1", "/out/result.tar", "aabbccdd", "urace-builder");
    let json = AttestationGenerator::to_json(&att);
    assert!(!json.is_empty());
    let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert!(parsed.is_object());
}

#[test]
fn attestation_has_correct_statement_type() {
    let att =
        AttestationGenerator::generate("work-2", "/out/result.tar", "aabbccdd", "urace-builder");
    assert_eq!(att.statement_type, "https://in-toto.io/Statement/v0.1");
}

#[test]
fn attestation_subject_contains_sha256() {
    let att =
        AttestationGenerator::generate("work-3", "/out/artifact.bin", "cafebabe", "urace-builder");
    assert_eq!(att.subject.len(), 1);
    let subject = &att.subject[0];
    assert_eq!(
        subject.digest.get("sha256").map(|s| s.as_str()),
        Some("cafebabe")
    );
}

#[test]
fn attestation_predicate_has_work_id() {
    let att = AttestationGenerator::generate("work-42", "/out/file", "deadbeef", "builder-id");
    assert_eq!(
        att.predicate.invocation.get("work_id").map(|s| s.as_str()),
        Some("work-42")
    );
}

#[test]
fn sigstore_verifier_skipped_without_endpoint() {
    let verifier = SigstoreVerifier::new(None);
    let signed = SignedAttestation {
        attestation_json: "{}".into(),
        signature_b64: "sigb64".into(),
        public_key_pem: "PEM".into(),
    };
    assert_eq!(verifier.verify(&signed), VerificationResult::Skipped);
}

#[test]
fn sigstore_verifier_unverified_with_endpoint() {
    let verifier = SigstoreVerifier::new(Some("https://sigstore.example.com".into()));
    let signed = SignedAttestation {
        attestation_json: "{}".into(),
        signature_b64: "sigb64".into(),
        public_key_pem: "PEM".into(),
    };
    assert_eq!(verifier.verify(&signed), VerificationResult::Unverified);
}

#[test]
fn verification_optional_true_when_no_endpoint() {
    let verifier = SigstoreVerifier::new(None);
    assert!(verifier.verification_optional());
}

#[test]
fn attestation_roundtrips_via_json() {
    let original =
        AttestationGenerator::generate("work-99", "/dist/pkg.tar.gz", "ff00ff00", "ci-builder");
    let json = AttestationGenerator::to_json(&original);
    let roundtrip: urace_adapters::WorkAttestation = serde_json::from_str(&json).unwrap();
    assert_eq!(roundtrip.statement_type, original.statement_type);
    assert_eq!(
        roundtrip.predicate.builder_id,
        original.predicate.builder_id
    );
    assert_eq!(roundtrip.subject[0].name, original.subject[0].name);
}
