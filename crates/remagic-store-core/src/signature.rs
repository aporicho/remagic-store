use crate::{CatalogError, CatalogV1};
use base64::engine::general_purpose::STANDARD;
use base64::Engine;
use ring::signature::{UnparsedPublicKey, ED25519};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use thiserror::Error;

pub const SIGNATURE_SCHEMA_V1: u32 = 1;
pub const TRUSTED_KEYS_SCHEMA_V1: u32 = 1;

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignatureAlgorithmV1 {
    Ed25519,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct CatalogSignatureV1 {
    pub schema: u32,
    pub key_id: String,
    pub algorithm: SignatureAlgorithmV1,
    /// Lowercase SHA-256 of the exact catalog bytes, used for diagnostics.
    pub catalog_sha256: String,
    /// Base64-encoded Ed25519 signature over the exact catalog bytes.
    pub signature: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TrustedKeyV1 {
    pub key_id: String,
    pub algorithm: SignatureAlgorithmV1,
    pub public_key: String,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct TrustedKeysV1 {
    pub schema: u32,
    pub keys: Vec<TrustedKeyV1>,
}

impl TrustedKeysV1 {
    pub fn validate(&self) -> Result<(), SignatureError> {
        if self.schema != TRUSTED_KEYS_SCHEMA_V1 {
            return Err(SignatureError::UnsupportedTrustSchema(self.schema));
        }
        if self.keys.is_empty() {
            return Err(SignatureError::InvalidTrustStore);
        }
        let mut seen = BTreeMap::new();
        for key in &self.keys {
            if key.key_id.is_empty() || seen.insert(&key.key_id, ()).is_some() {
                return Err(SignatureError::InvalidTrustStore);
            }
            decode_public_key(key)?;
        }
        Ok(())
    }

    fn find(&self, key_id: &str) -> Option<&TrustedKeyV1> {
        self.keys.iter().find(|key| key.key_id == key_id)
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct VerifiedCatalogV1 {
    pub catalog: CatalogV1,
    pub key_id: String,
    pub digest: String,
}

impl VerifiedCatalogV1 {
    pub fn verify(
        catalog_bytes: &[u8],
        signature_bytes: &[u8],
        trusted_keys: &TrustedKeysV1,
        now_unix: u64,
    ) -> Result<Self, SignatureError> {
        Self::verify_with_floor(catalog_bytes, signature_bytes, trusted_keys, now_unix, 0)
    }

    /// Verifies a catalog and rejects a signed replay older than the last
    /// revision durably accepted by ReMagic.
    pub fn verify_with_floor(
        catalog_bytes: &[u8],
        signature_bytes: &[u8],
        trusted_keys: &TrustedKeysV1,
        now_unix: u64,
        minimum_revision: u64,
    ) -> Result<Self, SignatureError> {
        trusted_keys.validate()?;
        let signature: CatalogSignatureV1 = serde_json::from_slice(signature_bytes)
            .map_err(|error| SignatureError::InvalidSignatureDocument(error.to_string()))?;
        if signature.schema != SIGNATURE_SCHEMA_V1 {
            return Err(SignatureError::UnsupportedSignatureSchema(signature.schema));
        }

        let digest = sha256_hex(catalog_bytes);
        if signature.catalog_sha256 != digest {
            return Err(SignatureError::DigestMismatch);
        }
        let key = trusted_keys
            .find(&signature.key_id)
            .ok_or_else(|| SignatureError::UntrustedKey(signature.key_id.clone()))?;
        if key.algorithm != signature.algorithm {
            return Err(SignatureError::AlgorithmMismatch);
        }

        let public_key = decode_public_key(key)?;
        let signature_value = STANDARD
            .decode(&signature.signature)
            .map_err(|_| SignatureError::InvalidSignatureEncoding)?;
        if signature_value.len() != 64 {
            return Err(SignatureError::InvalidSignatureEncoding);
        }
        UnparsedPublicKey::new(&ED25519, public_key)
            .verify(catalog_bytes, &signature_value)
            .map_err(|_| SignatureError::VerificationFailed)?;

        let catalog: CatalogV1 = serde_json::from_slice(catalog_bytes)
            .map_err(|error| SignatureError::InvalidCatalogDocument(error.to_string()))?;
        catalog.validate_first_party_v1()?;
        if catalog.publisher.key_id != signature.key_id {
            return Err(SignatureError::PublisherKeyMismatch);
        }
        if now_unix < catalog.generated_at_unix {
            return Err(SignatureError::CatalogNotYetValid);
        }
        if now_unix >= catalog.expires_at_unix {
            return Err(SignatureError::CatalogExpired);
        }
        if catalog.revision < minimum_revision {
            return Err(SignatureError::CatalogRevisionRollback {
                found: catalog.revision,
                minimum: minimum_revision,
            });
        }

        Ok(Self {
            catalog,
            key_id: signature.key_id,
            digest,
        })
    }
}

fn decode_public_key(key: &TrustedKeyV1) -> Result<Vec<u8>, SignatureError> {
    let decoded = STANDARD
        .decode(&key.public_key)
        .map_err(|_| SignatureError::InvalidPublicKey)?;
    if decoded.len() != 32 {
        return Err(SignatureError::InvalidPublicKey);
    }
    Ok(decoded)
}

fn sha256_hex(bytes: &[u8]) -> String {
    let hash = Sha256::digest(bytes);
    let mut encoded = String::with_capacity(64);
    for byte in hash {
        use std::fmt::Write;
        let _ = write!(encoded, "{byte:02x}");
    }
    encoded
}

#[derive(Clone, Debug, Error, Eq, PartialEq)]
pub enum SignatureError {
    #[error("unsupported trust-store schema {0}")]
    UnsupportedTrustSchema(u32),
    #[error("trust store is empty, contains duplicate ids, or has an empty id")]
    InvalidTrustStore,
    #[error("unsupported catalog-signature schema {0}")]
    UnsupportedSignatureSchema(u32),
    #[error("invalid signature document: {0}")]
    InvalidSignatureDocument(String),
    #[error("invalid catalog document: {0}")]
    InvalidCatalogDocument(String),
    #[error("catalog digest does not match signature metadata")]
    DigestMismatch,
    #[error("catalog key is not trusted: {0}")]
    UntrustedKey(String),
    #[error("signature algorithm does not match the trusted key")]
    AlgorithmMismatch,
    #[error("trusted public key is invalid")]
    InvalidPublicKey,
    #[error("signature encoding is invalid")]
    InvalidSignatureEncoding,
    #[error("signature verification failed")]
    VerificationFailed,
    #[error("catalog publisher key does not match the signing key")]
    PublisherKeyMismatch,
    #[error("catalog is not valid yet")]
    CatalogNotYetValid,
    #[error("catalog has expired")]
    CatalogExpired,
    #[error("catalog revision {found} is older than accepted revision {minimum}")]
    CatalogRevisionRollback { found: u64, minimum: u64 },
    #[error(transparent)]
    Catalog(#[from] CatalogError),
}
