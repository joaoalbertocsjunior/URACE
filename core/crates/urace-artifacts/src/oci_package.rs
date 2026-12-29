//! OCI artifact packaging for URACE capabilities.
//!
//! Implements OCI image-spec data structures in pure Rust — no external OCI registry
//! crate required. Produces a self-verifying capability package (manifest + config blob
//! + implementation layer).

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const OCI_MEDIA_TYPE_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
pub const OCI_MEDIA_TYPE_CONFIG: &str = "application/vnd.oci.image.config.v1+json";
pub const URACE_MEDIA_TYPE_CAPABILITY: &str = "application/vnd.urace.capability.v1+json";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OciDescriptor {
    pub media_type: String,
    /// Content digest in the form "sha256:<hex>".
    pub digest: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<HashMap<String, String>>,
}

impl OciDescriptor {
    pub fn from_bytes(media_type: &str, data: &[u8]) -> Self {
        use sha2::Digest;
        let digest = format!("sha256:{}", hex::encode(sha2::Sha256::digest(data)));
        Self {
            media_type: media_type.to_owned(),
            digest,
            size: data.len() as u64,
            annotations: None,
        }
    }

    pub fn verify(&self, data: &[u8]) -> bool {
        use sha2::Digest;
        let expected = format!("sha256:{}", hex::encode(sha2::Sha256::digest(data)));
        self.digest == expected && self.size == data.len() as u64
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OciManifest {
    pub schema_version: u32,
    pub media_type: String,
    pub config: OciDescriptor,
    pub layers: Vec<OciDescriptor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UraceCapabilityConfig {
    pub capability_id: String,
    pub capability_name: String,
    pub version: String,
    pub description: String,
    pub interface_definitions: Vec<String>,
    pub dependency_declarations: Vec<String>,
    pub execution_constraints: HashMap<String, String>,
    pub validation_results: Vec<String>,
    pub provenance_attestation_ids: Vec<String>,
    /// RFC 3339 creation timestamp.
    pub created: String,
}

/// A packaged URACE capability as an OCI artifact.
pub struct OciCapabilityPackage {
    pub manifest: OciManifest,
    pub config_bytes: Vec<u8>,
    pub layers: Vec<(OciDescriptor, Vec<u8>)>,
}

impl OciCapabilityPackage {
    pub fn new(config: UraceCapabilityConfig, implementation: Vec<u8>) -> Self {
        let config_bytes = serde_json::to_vec(&config).unwrap_or_default();
        let config_desc = OciDescriptor::from_bytes(OCI_MEDIA_TYPE_CONFIG, &config_bytes);
        let impl_desc = OciDescriptor::from_bytes(URACE_MEDIA_TYPE_CAPABILITY, &implementation);
        let manifest = OciManifest {
            schema_version: 2,
            media_type: OCI_MEDIA_TYPE_MANIFEST.to_owned(),
            config: config_desc,
            layers: vec![impl_desc.clone()],
            annotations: None,
        };
        Self {
            manifest,
            config_bytes,
            layers: vec![(impl_desc, implementation)],
        }
    }

    pub fn manifest_digest(&self) -> String {
        use sha2::Digest;
        let manifest_bytes = serde_json::to_vec(&self.manifest).unwrap_or_default();
        format!(
            "sha256:{}",
            hex::encode(sha2::Sha256::digest(&manifest_bytes))
        )
    }

    pub fn verify_integrity(&self) -> bool {
        for (desc, data) in &self.layers {
            if !desc.verify(data) {
                return false;
            }
        }
        self.manifest.config.verify(&self.config_bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> UraceCapabilityConfig {
        UraceCapabilityConfig {
            capability_id: "cap-001".to_owned(),
            capability_name: "test-capability".to_owned(),
            version: "1.0.0".to_owned(),
            description: "A test capability".to_owned(),
            interface_definitions: vec!["IFoo".to_owned()],
            dependency_declarations: vec![],
            execution_constraints: HashMap::new(),
            validation_results: vec![],
            provenance_attestation_ids: vec![],
            created: "2026-01-01T00:00:00Z".to_owned(),
        }
    }

    #[test]
    fn test_oci_descriptor_from_bytes() {
        let data = b"test data for descriptor";
        let desc = OciDescriptor::from_bytes(OCI_MEDIA_TYPE_CONFIG, data);
        assert!(
            desc.digest.starts_with("sha256:"),
            "digest must start with sha256:"
        );
        assert_eq!(desc.size, data.len() as u64);
        assert_eq!(desc.media_type, OCI_MEDIA_TYPE_CONFIG);
    }

    #[test]
    fn test_oci_descriptor_verify_ok() {
        let data = b"verified content";
        let desc = OciDescriptor::from_bytes(OCI_MEDIA_TYPE_MANIFEST, data);
        assert!(desc.verify(data), "verify must pass for correct data");
    }

    #[test]
    fn test_oci_descriptor_verify_tampered() {
        let data = b"original content";
        let desc = OciDescriptor::from_bytes(OCI_MEDIA_TYPE_CONFIG, data);
        let tampered = b"tampered content!";
        assert!(!desc.verify(tampered), "verify must fail for tampered data");
    }

    #[test]
    fn test_oci_package_integrity() {
        let config = sample_config();
        let impl_bytes = b"implementation bytecode".to_vec();
        let pkg = OciCapabilityPackage::new(config, impl_bytes);
        assert!(
            pkg.verify_integrity(),
            "fresh package must have valid integrity"
        );
    }

    #[test]
    fn test_oci_package_manifest_digest_format() {
        let config = sample_config();
        let pkg = OciCapabilityPackage::new(config, b"impl".to_vec());
        let digest = pkg.manifest_digest();
        assert!(
            digest.starts_with("sha256:"),
            "manifest digest must start with sha256:"
        );
        assert_eq!(
            digest.len(),
            "sha256:".len() + 64,
            "hex-encoded SHA-256 must be 64 chars"
        );
    }
}
