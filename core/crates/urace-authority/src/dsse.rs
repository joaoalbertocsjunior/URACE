use base64::{engine::general_purpose::STANDARD as B64, Engine};
use ed25519_dalek::{Signature, Signer, SigningKey, Verifier, VerifyingKey};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DsseEnvelope {
    pub payload_type: String,
    pub payload: String, // base64
    pub signatures: Vec<DsseSignature>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DsseSignature {
    pub keyid: String, // Ed25519 pubkey hex
    pub sig: String,   // base64
}

impl DsseEnvelope {
    pub fn sign(payload_type: &str, payload: &[u8], key: &SigningKey) -> Self {
        let pae = Self::pae(payload_type, payload);
        let sig: Signature = key.sign(&pae);
        DsseEnvelope {
            payload_type: payload_type.to_owned(),
            payload: B64.encode(payload),
            signatures: vec![DsseSignature {
                keyid: hex::encode(key.verifying_key().as_bytes()),
                sig: B64.encode(sig.to_bytes()),
            }],
        }
    }

    pub fn verify(&self, vk: &VerifyingKey) -> Result<(), DsseError> {
        let payload_bytes = B64
            .decode(&self.payload)
            .map_err(|_| DsseError::InvalidPayloadEncoding)?;
        let pae = Self::pae(&self.payload_type, &payload_bytes);
        let expected_keyid = hex::encode(vk.as_bytes());
        for s in &self.signatures {
            if s.keyid != expected_keyid {
                continue;
            }
            let sig_bytes = B64
                .decode(&s.sig)
                .map_err(|_| DsseError::InvalidSignatureEncoding)?;
            let arr: [u8; 64] = sig_bytes
                .try_into()
                .map_err(|_| DsseError::InvalidSignatureEncoding)?;
            let sig = Signature::from_bytes(&arr);
            vk.verify(&pae, &sig)
                .map_err(|_| DsseError::SignatureInvalid)?;
            return Ok(());
        }
        Err(DsseError::NoMatchingSignature)
    }

    pub fn payload_bytes(&self) -> Result<Vec<u8>, DsseError> {
        B64.decode(&self.payload)
            .map_err(|_| DsseError::InvalidPayloadEncoding)
    }

    fn pae(pt: &str, payload: &[u8]) -> Vec<u8> {
        let mut v = Vec::new();
        v.extend_from_slice(b"DSSEv1 ");
        v.extend_from_slice(pt.len().to_string().as_bytes());
        v.push(b' ');
        v.extend_from_slice(pt.as_bytes());
        v.push(b' ');
        v.extend_from_slice(payload.len().to_string().as_bytes());
        v.push(b' ');
        v.extend_from_slice(payload);
        v
    }
}

#[derive(Debug, PartialEq)]
pub enum DsseError {
    InvalidPayloadEncoding,
    InvalidSignatureEncoding,
    SignatureInvalid,
    NoMatchingSignature,
}

#[cfg(test)]
mod tests {
    use super::*;
    use ed25519_dalek::SigningKey;
    use rand::rngs::OsRng;

    #[test]
    fn test_roundtrip() {
        let k = SigningKey::generate(&mut OsRng);
        let e = DsseEnvelope::sign("application/vnd.urace.test+json", b"payload", &k);
        assert!(e.verify(&k.verifying_key()).is_ok());
    }
    #[test]
    fn test_tampered_payload_rejected() {
        let k = SigningKey::generate(&mut OsRng);
        let mut e = DsseEnvelope::sign("application/vnd.urace.test+json", b"original", &k);
        e.payload = B64.encode(b"tampered");
        assert_eq!(
            e.verify(&k.verifying_key()),
            Err(DsseError::SignatureInvalid)
        );
    }
    #[test]
    fn test_wrong_key_rejected() {
        let k1 = SigningKey::generate(&mut OsRng);
        let k2 = SigningKey::generate(&mut OsRng);
        let e = DsseEnvelope::sign("application/vnd.urace.test+json", b"payload", &k1);
        assert_eq!(
            e.verify(&k2.verifying_key()),
            Err(DsseError::NoMatchingSignature)
        );
    }
    #[test]
    fn test_payload_roundtrip() {
        let k = SigningKey::generate(&mut OsRng);
        let e = DsseEnvelope::sign("t", b"hello world", &k);
        assert_eq!(e.payload_bytes().unwrap(), b"hello world");
    }
    #[test]
    fn test_pae_deterministic() {
        let p1 = DsseEnvelope::pae("t", b"p");
        let p2 = DsseEnvelope::pae("t", b"p");
        assert_eq!(p1, p2);
    }
}
