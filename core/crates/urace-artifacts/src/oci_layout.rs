//! OCI Image Layout spec implementation for URACE capability artifacts.
//!
//! Implements the OCI image layout spec directly (directory structure + JSON
//! files) without an external OCI crate.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

pub const OCI_LAYOUT_VERSION: &str = "1.0.0";
pub const MEDIA_TYPE_OCI_LAYOUT: &str = "application/vnd.oci.layout.header.v1+json";
pub const MEDIA_TYPE_IMAGE_INDEX: &str = "application/vnd.oci.image.index.v1+json";
pub const MEDIA_TYPE_IMAGE_MANIFEST: &str = "application/vnd.oci.image.manifest.v1+json";
pub const MEDIA_TYPE_IMAGE_CONFIG: &str = "application/vnd.oci.image.config.v1+json";
pub const MEDIA_TYPE_LAYER: &str = "application/vnd.oci.image.layer.v1.tar";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OciLayoutHeader {
    #[serde(rename = "imageLayoutVersion")]
    pub image_layout_version: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OciDescriptor {
    #[serde(rename = "mediaType")]
    pub media_type: String,
    /// Content digest in the form "sha256:<hex>".
    pub digest: String,
    pub size: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<HashMap<String, String>>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OciIndex {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(rename = "mediaType")]
    pub media_type: String,
    pub manifests: Vec<OciDescriptor>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OciManifest {
    #[serde(rename = "schemaVersion")]
    pub schema_version: u32,
    #[serde(rename = "mediaType")]
    pub media_type: String,
    pub config: OciDescriptor,
    pub layers: Vec<OciDescriptor>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub annotations: Option<HashMap<String, String>>,
}

/// URACE capability manifest embedded as the OCI config blob.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UraceCapabilityConfig {
    pub capability_id: String,
    pub capability_name: String,
    pub version: String,
    pub interface_definitions: Vec<String>,
    pub dependency_declarations: Vec<String>,
    pub execution_constraints: Vec<String>,
    pub validation_results: Vec<String>,
    /// DSSE envelope IDs for provenance attestations.
    pub provenance_attestations: Vec<String>,
    pub content_digests: HashMap<String, String>,
}

/// In-memory OCI artifact builder.
pub struct OciArtifactBuilder {
    config: UraceCapabilityConfig,
    layers: Vec<(Vec<u8>, String)>,
}

impl OciArtifactBuilder {
    pub fn new(config: UraceCapabilityConfig) -> Self {
        Self {
            config,
            layers: vec![],
        }
    }

    pub fn add_layer(&mut self, content: Vec<u8>, media_type: &str) {
        self.layers.push((content, media_type.to_owned()));
    }

    /// Build the OCI layout as an in-memory map of digest → bytes plus index.
    pub fn build(&self) -> Result<OciArtifact, OciError> {
        use sha2::{Digest, Sha256};

        let config_bytes =
            serde_json::to_vec(&self.config).map_err(|e| OciError::Serialization(e.to_string()))?;
        let config_digest = format!("sha256:{}", hex::encode(Sha256::digest(&config_bytes)));
        let config_desc = OciDescriptor {
            media_type: MEDIA_TYPE_IMAGE_CONFIG.to_owned(),
            digest: config_digest.clone(),
            size: config_bytes.len() as u64,
            annotations: None,
        };

        let mut layer_descs = vec![];
        let mut blobs: HashMap<String, Vec<u8>> = HashMap::new();
        blobs.insert(config_digest.clone(), config_bytes);

        for (content, media_type) in &self.layers {
            let digest = format!("sha256:{}", hex::encode(Sha256::digest(content)));
            layer_descs.push(OciDescriptor {
                media_type: media_type.clone(),
                digest: digest.clone(),
                size: content.len() as u64,
                annotations: None,
            });
            blobs.insert(digest, content.clone());
        }

        let manifest = OciManifest {
            schema_version: 2,
            media_type: MEDIA_TYPE_IMAGE_MANIFEST.to_owned(),
            config: config_desc,
            layers: layer_descs,
            annotations: None,
        };
        let manifest_bytes =
            serde_json::to_vec(&manifest).map_err(|e| OciError::Serialization(e.to_string()))?;
        let manifest_digest = format!("sha256:{}", hex::encode(Sha256::digest(&manifest_bytes)));
        let manifest_size = manifest_bytes.len() as u64;
        blobs.insert(manifest_digest.clone(), manifest_bytes);

        let index = OciIndex {
            schema_version: 2,
            media_type: MEDIA_TYPE_IMAGE_INDEX.to_owned(),
            manifests: vec![OciDescriptor {
                media_type: MEDIA_TYPE_IMAGE_MANIFEST.to_owned(),
                digest: manifest_digest,
                size: manifest_size,
                annotations: None,
            }],
        };

        Ok(OciArtifact {
            blobs,
            index,
            layout_version: OCI_LAYOUT_VERSION.to_owned(),
        })
    }
}

/// An OCI artifact represented as an in-memory blob store plus an index.
#[derive(Debug)]
pub struct OciArtifact {
    pub blobs: HashMap<String, Vec<u8>>,
    pub index: OciIndex,
    pub layout_version: String,
}

impl OciArtifact {
    /// Verify all blobs have correct SHA-256 digests.
    pub fn verify_integrity(&self) -> Result<(), OciError> {
        use sha2::{Digest, Sha256};
        for (digest_str, content) in &self.blobs {
            let computed = format!("sha256:{}", hex::encode(Sha256::digest(content)));
            if &computed != digest_str {
                return Err(OciError::DigestMismatch {
                    expected: digest_str.clone(),
                    got: computed,
                });
            }
        }
        Ok(())
    }
}

#[derive(Debug)]
pub enum OciError {
    Serialization(String),
    DigestMismatch { expected: String, got: String },
    InvalidLayout(String),
}

// ── OCI-spec–backed exporter (feature = "oci-layout") ────────────────────────

#[cfg(feature = "oci-layout")]
pub use oci_layout_exporter::{OciLayoutError, OciLayoutExporter};

#[cfg(feature = "oci-layout")]
mod oci_layout_exporter {
    use oci_spec::image::{DescriptorBuilder, ImageIndexBuilder, MediaType, OciLayoutBuilder};
    use sha2::{Digest, Sha256};
    use std::fs;
    use std::path::Path;

    pub struct OciLayoutExporter;

    impl OciLayoutExporter {
        /// Write a minimal OCI image layout to `dest_dir`:
        ///   dest_dir/oci-layout          — {"imageLayoutVersion":"1.0.0"}
        ///   dest_dir/index.json          — ImageIndex with one manifest descriptor
        ///   dest_dir/blobs/sha256/<hash> — the artifact bytes
        pub fn export(
            _artifact_id: &str,
            artifact_bytes: &[u8],
            dest_dir: &Path,
        ) -> Result<(), OciLayoutError> {
            // 1. Create blobs/sha256/ directory.
            let blobs_dir = dest_dir.join("blobs").join("sha256");
            fs::create_dir_all(&blobs_dir)?;

            // 2. Compute SHA-256 and write blob file.
            let hash_hex = hex::encode(Sha256::digest(artifact_bytes));
            fs::write(blobs_dir.join(&hash_hex), artifact_bytes)?;

            // 3. Write oci-layout file.
            let layout = OciLayoutBuilder::default()
                .image_layout_version("1.0.0")
                .build()
                .expect("OciLayoutBuilder with version is infallible");
            let layout_json = serde_json::to_string(&layout)?;
            fs::write(dest_dir.join("oci-layout"), layout_json)?;

            // 4. Build Descriptor for the blob.
            let digest_str = format!("sha256:{}", hash_hex);
            let descriptor = DescriptorBuilder::default()
                .media_type(MediaType::ImageLayer)
                .digest(digest_str)
                .size(artifact_bytes.len() as i64)
                .build()
                .expect("DescriptorBuilder with required fields is infallible");

            // 5. Build ImageIndex with that descriptor and write index.json.
            let index = ImageIndexBuilder::default()
                .schema_version(2u32)
                .manifests(vec![descriptor])
                .build()
                .expect("ImageIndexBuilder with required fields is infallible");
            let index_json = serde_json::to_string(&index)?;
            fs::write(dest_dir.join("index.json"), index_json)?;

            Ok(())
        }
    }

    #[derive(Debug, thiserror::Error)]
    pub enum OciLayoutError {
        #[error("io: {0}")]
        Io(#[from] std::io::Error),
        #[error("json: {0}")]
        Json(#[from] serde_json::Error),
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use tempfile::tempdir;

        #[test]
        fn test_oci_layout_produces_valid_index() {
            let dir = tempdir().unwrap();
            OciLayoutExporter::export("test-artifact", b"hello world", dir.path()).unwrap();
            let index_bytes = std::fs::read(dir.path().join("index.json")).unwrap();
            let index: serde_json::Value = serde_json::from_slice(&index_bytes).unwrap();
            assert_eq!(index["schemaVersion"], 2);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_config() -> UraceCapabilityConfig {
        UraceCapabilityConfig {
            capability_id: "cap-001".to_owned(),
            capability_name: "test-cap".to_owned(),
            version: "1.0.0".to_owned(),
            interface_definitions: vec!["IFoo".to_owned()],
            dependency_declarations: vec![],
            execution_constraints: vec![],
            validation_results: vec![],
            provenance_attestations: vec![],
            content_digests: HashMap::new(),
        }
    }

    #[test]
    fn test_oci_builder_produces_valid_layout() {
        let mut builder = OciArtifactBuilder::new(sample_config());
        builder.add_layer(b"layer-content".to_vec(), MEDIA_TYPE_LAYER);
        let artifact = builder.build().expect("build failed");
        assert!(artifact.verify_integrity().is_ok());
        assert_eq!(artifact.index.manifests.len(), 1);
        assert!(!artifact.blobs.is_empty());
    }

    #[test]
    fn test_oci_config_roundtrip() {
        let cfg = sample_config();
        let bytes = serde_json::to_vec(&cfg).unwrap();
        let restored: UraceCapabilityConfig = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(cfg, restored);
    }

    #[test]
    fn test_oci_digest_format() {
        let mut builder = OciArtifactBuilder::new(sample_config());
        builder.add_layer(b"data".to_vec(), MEDIA_TYPE_LAYER);
        let artifact = builder.build().unwrap();
        for digest in artifact.blobs.keys() {
            assert!(
                digest.starts_with("sha256:"),
                "digest must start with sha256:"
            );
        }
    }

    #[test]
    fn test_oci_tampered_blob_detected() {
        let builder = OciArtifactBuilder::new(sample_config());
        let mut artifact = builder.build().unwrap();
        // Mutate the bytes of the first blob without updating its key.
        let key = artifact.blobs.keys().next().unwrap().clone();
        artifact.blobs.get_mut(&key).unwrap().push(0xFF);
        assert!(
            matches!(
                artifact.verify_integrity(),
                Err(OciError::DigestMismatch { .. })
            ),
            "tampered blob must be detected"
        );
    }
}
