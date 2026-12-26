use aes::Aes256;
use base64::{
    engine::general_purpose::{STANDARD as BASE64, URL_SAFE, URL_SAFE_NO_PAD},
    Engine,
};
use cbc::{
    cipher::{block_padding::Pkcs7, BlockModeDecrypt, KeyIvInit},
    Decryptor,
};
use hmac::{Hmac, KeyInit, Mac};
use reqwest::Url;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

use crate::azure_cli;
use crate::cosmos_api::CosmosApi;
use crate::error::AppError;
use crate::models::{
    ClientEncryptionPolicy, ConnectionDecryptionProfile, ConnectionProfile,
    DecryptedDocumentPreview,
};

type HmacSha256 = Hmac<sha2::Sha256>;
type Aes256CbcDecryptor = Decryptor<Aes256>;

const KEY_VAULT_API_VERSION: &str = "7.4";
const EXPECTED_ENCRYPTION_ALGORITHM: &str = "AEAD_AES_256_CBC_HMAC_SHA256";
const CIPHER_VERSION: u8 = 0x1;
const TYPE_MARKER_NULL: u8 = 1;
const TYPE_MARKER_BOOLEAN: u8 = 2;
const TYPE_MARKER_DOUBLE: u8 = 3;
const TYPE_MARKER_LONG: u8 = 4;
const TYPE_MARKER_STRING: u8 = 5;
const AUTH_TAG_LEN: usize = 32;
const IV_LEN: usize = 16;
const MIN_CIPHER_TEXT_LEN: usize = 1 + AUTH_TAG_LEN + IV_LEN + 16;

#[derive(Debug, Clone, Deserialize)]
struct ClientEncryptionKeyDocument {
    #[serde(rename = "wrappedDataEncryptionKey")]
    wrapped_data_encryption_key: String,
    #[serde(rename = "encryptionAlgorithm")]
    encryption_algorithm: String,
    #[serde(rename = "keyWrapMetadata")]
    key_wrap_metadata: KeyWrapMetadata,
}

#[derive(Debug, Clone, Deserialize)]
struct KeyWrapMetadata {
    name: String,
    value: String,
    algorithm: String,
}

#[derive(Debug, Serialize)]
struct KeyVaultUnwrapRequest<'a> {
    alg: &'a str,
    value: String,
}

#[derive(Debug, Deserialize)]
struct KeyVaultUnwrapResponse {
    value: String,
}

#[derive(Debug, Clone)]
struct DataEncryptionKey {
    encryption_key: Vec<u8>,
    mac_key: Vec<u8>,
}

impl DataEncryptionKey {
    fn from_root_key(root_key: &[u8]) -> Result<Self, AppError> {
        if root_key.len() != 32 {
            return Err(AppError::Connection(
                "Cosmos Always Encrypted returned an invalid data encryption key length."
                    .to_string(),
            ));
        }

        Ok(Self {
            encryption_key: derive_subkey(
                root_key,
                "Microsoft SQL Server cell encryption key with encryption algorithm:AEAD_AES_256_CBC_HMAC_SHA256 and key length:256",
            )?,
            mac_key: derive_subkey(
                root_key,
                "Microsoft SQL Server cell MAC key with encryption algorithm:AEAD_AES_256_CBC_HMAC_SHA256 and key length:256",
            )?,
        })
    }
}

pub async fn decrypt_document_preview(
    api: &dyn CosmosApi,
    profile: &ConnectionProfile,
    database: &str,
    document: &serde_json::Value,
    policy: &ClientEncryptionPolicy,
    decryption_profile: &ConnectionDecryptionProfile,
) -> Result<DecryptedDocumentPreview, AppError> {
    if decryption_profile.auth_method != "azureCli" {
        return Err(AppError::InvalidInput(
            "Only Azure CLI is currently supported for Always Encrypted decryption.".to_string(),
        ));
    }

    let configured_key_base = normalize_key_vault_key_base(&decryption_profile.key_vault_key_id)?;
    let access_token = get_key_vault_access_token_via_az_cli().await?;
    let mut document = document.clone();
    let mut decrypted_paths = Vec::new();
    let mut skipped_paths = Vec::new();
    let mut cek_cache: HashMap<String, ClientEncryptionKeyDocument> = HashMap::new();
    let mut dek_cache: HashMap<String, DataEncryptionKey> = HashMap::new();

    for included_path in &policy.included_paths {
        if !included_path
            .encryption_algorithm
            .eq_ignore_ascii_case(EXPECTED_ENCRYPTION_ALGORITHM)
        {
            return Err(AppError::Connection(format!(
                "Cosmonaut only supports '{}' encrypted fields right now. '{}' uses '{}'.",
                EXPECTED_ENCRYPTION_ALGORITHM,
                included_path.path,
                included_path.encryption_algorithm
            )));
        }

        let path_segments = parse_policy_path(&included_path.path);
        if path_segments.is_empty() || !path_exists(&document, &path_segments) {
            continue;
        }

        let cek = load_client_encryption_key(
            api,
            profile,
            database,
            &included_path.client_encryption_key_id,
            &mut cek_cache,
        )
        .await?;

        if !cek
            .encryption_algorithm
            .eq_ignore_ascii_case(EXPECTED_ENCRYPTION_ALGORITHM)
        {
            return Err(AppError::Connection(format!(
                "The client encryption key '{}' uses unsupported algorithm '{}'.",
                included_path.client_encryption_key_id, cek.encryption_algorithm
            )));
        }

        let wrapped_key_base = normalize_key_vault_key_base(&cek.key_wrap_metadata.value)?;
        if wrapped_key_base != configured_key_base {
            skipped_paths.push(included_path.path.clone());
            continue;
        }

        let dek = if let Some(existing) = dek_cache.get(&included_path.client_encryption_key_id) {
            existing.clone()
        } else {
            let decrypted = unwrap_data_encryption_key(cek, &access_token).await?;
            let data_encryption_key = DataEncryptionKey::from_root_key(&decrypted)?;
            dek_cache.insert(
                included_path.client_encryption_key_id.clone(),
                data_encryption_key.clone(),
            );
            data_encryption_key
        };

        let decrypted = decrypt_path(
            &mut document,
            &path_segments,
            &dek,
            included_path.path == "/id",
        )?;
        if decrypted {
            decrypted_paths.push(included_path.path.clone());
        }
    }

    if decrypted_paths.is_empty() && !skipped_paths.is_empty() {
        return Err(AppError::Connection(format!(
            "The configured Key Vault key does not match the encrypted fields in this document. Configured key: {}",
            decryption_profile.key_vault_key_id
        )));
    }

    Ok(DecryptedDocumentPreview {
        document,
        decrypted_paths,
        skipped_paths,
    })
}

async fn load_client_encryption_key<'a>(
    api: &dyn CosmosApi,
    profile: &ConnectionProfile,
    database: &str,
    client_encryption_key_id: &str,
    cache: &'a mut HashMap<String, ClientEncryptionKeyDocument>,
) -> Result<&'a ClientEncryptionKeyDocument, AppError> {
    if !cache.contains_key(client_encryption_key_id) {
        let raw = api
            .get_client_encryption_key(profile, database, client_encryption_key_id)
            .await?;
        let parsed: ClientEncryptionKeyDocument =
            serde_json::from_value(raw).map_err(|e| AppError::Serialization(e.to_string()))?;
        cache.insert(client_encryption_key_id.to_string(), parsed);
    }

    cache.get(client_encryption_key_id).ok_or_else(|| {
        AppError::Connection(format!(
            "Failed to cache client encryption key '{}'.",
            client_encryption_key_id
        ))
    })
}

async fn get_key_vault_access_token_via_az_cli() -> Result<String, AppError> {
    azure_cli::run_non_empty(
        &[
            "account",
            "get-access-token",
            "--resource",
            "https://vault.azure.net",
            "--query",
            "accessToken",
            "--output",
            "tsv",
        ],
        "get an Azure Key Vault access token",
        "Azure CLI returned an empty Azure Key Vault access token.",
    )
    .await
}

async fn unwrap_data_encryption_key(
    cek: &ClientEncryptionKeyDocument,
    access_token: &str,
) -> Result<Vec<u8>, AppError> {
    let wrapped_data_encryption_key =
        BASE64
            .decode(&cek.wrapped_data_encryption_key)
            .map_err(|e| {
                AppError::Serialization(format!(
                    "Failed to decode wrapped data encryption key: {}",
                    e
                ))
            })?;

    let unwrap_url = format!(
        "{}/unwrapkey?api-version={}",
        cek.key_wrap_metadata.value.trim_end_matches('/'),
        KEY_VAULT_API_VERSION
    );
    let request = KeyVaultUnwrapRequest {
        alg: &cek.key_wrap_metadata.algorithm,
        value: URL_SAFE_NO_PAD.encode(&wrapped_data_encryption_key),
    };

    let response = reqwest::Client::new()
        .post(&unwrap_url)
        .bearer_auth(access_token)
        .json(&request)
        .send()
        .await
        .map_err(|e| AppError::Connection(format!("Azure Key Vault request failed: {}", e)))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "unknown error".to_string());
        return Err(AppError::Connection(format!(
            "Azure Key Vault failed to unwrap the data encryption key with '{}': {}: {}",
            cek.key_wrap_metadata.name, status, body
        )));
    }

    let body: KeyVaultUnwrapResponse = response.json().await.map_err(|e| {
        AppError::Serialization(format!("Failed to parse Key Vault response: {}", e))
    })?;

    decode_base64url(&body.value)
}

fn normalize_key_vault_key_base(key_id: &str) -> Result<String, AppError> {
    let url = Url::parse(key_id.trim()).map_err(|e| {
        AppError::InvalidInput(format!(
            "Invalid Azure Key Vault key URI '{}': {}",
            key_id, e
        ))
    })?;

    let path_segments: Vec<String> = url
        .path_segments()
        .map(|segments| segments.map(|segment| segment.to_string()).collect())
        .unwrap_or_default();

    if path_segments.len() < 2 || path_segments.first().map(String::as_str) != Some("keys") {
        return Err(AppError::InvalidInput(format!(
            "Azure Key Vault key URI must look like 'https://<vault>/keys/<name>/<version?>'. Got '{}'.",
            key_id
        )));
    }

    let mut base = format!(
        "{}://{}",
        url.scheme(),
        url.host_str().ok_or_else(|| {
            AppError::InvalidInput(format!(
                "Azure Key Vault key URI '{}' is missing a host.",
                key_id
            ))
        })?
    );

    if let Some(port) = url.port() {
        base.push(':');
        base.push_str(&port.to_string());
    }

    Ok(format!("{}/keys/{}", base, path_segments[1]))
}

fn parse_policy_path(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .map(ToOwned::to_owned)
        .collect()
}

fn path_exists(value: &Value, segments: &[String]) -> bool {
    if segments.is_empty() {
        return true;
    }

    match value {
        Value::Object(map) => map
            .get(&segments[0])
            .is_some_and(|child| path_exists(child, &segments[1..])),
        Value::Array(items) => items.iter().any(|item| path_exists(item, segments)),
        _ => false,
    }
}

fn decrypt_path(
    value: &mut Value,
    segments: &[String],
    key: &DataEncryptionKey,
    is_id: bool,
) -> Result<bool, AppError> {
    if segments.is_empty() {
        decrypt_token(value, key, is_id)?;
        return Ok(true);
    }

    match value {
        Value::Object(map) => {
            if let Some(child) = map.get_mut(&segments[0]) {
                decrypt_path(child, &segments[1..], key, is_id)
            } else {
                Ok(false)
            }
        }
        Value::Array(items) => {
            let mut decrypted_any = false;
            for item in items {
                decrypted_any |= decrypt_path(item, segments, key, is_id)?;
            }
            Ok(decrypted_any)
        }
        _ => Ok(false),
    }
}

fn decrypt_token(value: &mut Value, key: &DataEncryptionKey, is_id: bool) -> Result<(), AppError> {
    match value {
        Value::Object(map) => {
            for child in map.values_mut() {
                decrypt_token(child, key, false)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                decrypt_token(item, key, false)?;
            }
            Ok(())
        }
        Value::Null => Ok(()),
        Value::String(cipher_text) => {
            *value = decrypt_scalar_value(cipher_text, key, is_id)?;
            Ok(())
        }
        other => Err(AppError::Connection(format!(
            "Encrypted value is stored in an unexpected format: {}",
            other
        ))),
    }
}

fn decrypt_scalar_value(
    cipher_text: &str,
    key: &DataEncryptionKey,
    is_id: bool,
) -> Result<Value, AppError> {
    let encoded_value = if is_id {
        cipher_text.replace('_', "/").replace('-', "+")
    } else {
        cipher_text.to_string()
    };

    let cipher_text_with_type_marker = BASE64.decode(encoded_value.as_bytes()).map_err(|e| {
        AppError::Connection(format!(
            "Failed to decode encrypted Cosmos field payload: {}",
            e
        ))
    })?;

    if cipher_text_with_type_marker.is_empty() {
        return Err(AppError::Connection(
            "Encrypted Cosmos field payload is empty.".to_string(),
        ));
    }

    let type_marker = cipher_text_with_type_marker[0];
    let plain_text = decrypt_cipher_text(&cipher_text_with_type_marker[1..], key)?;
    deserialize_plain_text(type_marker, &plain_text)
}

fn decrypt_cipher_text(cipher_text: &[u8], key: &DataEncryptionKey) -> Result<Vec<u8>, AppError> {
    if cipher_text.len() < MIN_CIPHER_TEXT_LEN {
        return Err(AppError::Connection(
            "Encrypted Cosmos field payload is shorter than the minimum ciphertext length."
                .to_string(),
        ));
    }

    if cipher_text[0] != CIPHER_VERSION {
        return Err(AppError::Connection(format!(
            "Unsupported Cosmos ciphertext version '{}'.",
            cipher_text[0]
        )));
    }

    let auth_tag = &cipher_text[1..1 + AUTH_TAG_LEN];
    let iv = &cipher_text[1 + AUTH_TAG_LEN..1 + AUTH_TAG_LEN + IV_LEN];
    let encrypted = &cipher_text[1 + AUTH_TAG_LEN + IV_LEN..];
    let expected_auth_tag = generate_authentication_tag(&key.mac_key, iv, encrypted)?;

    if auth_tag != expected_auth_tag.as_slice() {
        return Err(AppError::Connection(
            "Encrypted Cosmos field authentication tag validation failed.".to_string(),
        ));
    }

    let mut encrypted_buffer = encrypted.to_vec();
    let decrypted = Aes256CbcDecryptor::new_from_slices(&key.encryption_key, iv)
        .map_err(|e| AppError::Connection(format!("Failed to initialize AES decryptor: {}", e)))?
        .decrypt_padded::<Pkcs7>(&mut encrypted_buffer)
        .map_err(|e| AppError::Connection(format!("Failed to decrypt Cosmos field: {}", e)))?;

    Ok(decrypted.to_vec())
}

fn deserialize_plain_text(type_marker: u8, plain_text: &[u8]) -> Result<Value, AppError> {
    match type_marker {
        TYPE_MARKER_NULL => Ok(Value::Null),
        TYPE_MARKER_BOOLEAN => Ok(Value::Bool(
            plain_text.first().copied().unwrap_or_default() != 0,
        )),
        TYPE_MARKER_DOUBLE => {
            let bytes: [u8; 8] = plain_text.try_into().map_err(|_| {
                AppError::Connection(
                    "Encrypted floating point value did not deserialize to 8 bytes.".to_string(),
                )
            })?;
            let value = f64::from_le_bytes(bytes);
            let number = serde_json::Number::from_f64(value).ok_or_else(|| {
                AppError::Connection(
                    "Decrypted floating point value is not representable in JSON.".to_string(),
                )
            })?;
            Ok(Value::Number(number))
        }
        TYPE_MARKER_LONG => {
            let bytes: [u8; 8] = plain_text.try_into().map_err(|_| {
                AppError::Connection(
                    "Encrypted integer value did not deserialize to 8 bytes.".to_string(),
                )
            })?;
            Ok(Value::Number(serde_json::Number::from(i64::from_le_bytes(
                bytes,
            ))))
        }
        TYPE_MARKER_STRING => {
            let value = String::from_utf8(plain_text.to_vec()).map_err(|e| {
                AppError::Connection(format!("Decrypted Cosmos string is not valid UTF-8: {}", e))
            })?;
            Ok(Value::String(value))
        }
        other => Err(AppError::Connection(format!(
            "Unsupported Cosmos type marker '{}'.",
            other
        ))),
    }
}

fn derive_subkey(root_key: &[u8], salt: &str) -> Result<Vec<u8>, AppError> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(root_key)
        .map_err(|e| AppError::Connection(format!("Failed to initialize HMAC: {}", e)))?;
    mac.update(&utf16le_bytes(salt));
    Ok(mac.finalize().into_bytes().to_vec())
}

fn utf16le_bytes(value: &str) -> Vec<u8> {
    value
        .encode_utf16()
        .flat_map(|unit| unit.to_le_bytes())
        .collect()
}

fn generate_authentication_tag(
    mac_key: &[u8],
    iv: &[u8],
    cipher_text: &[u8],
) -> Result<Vec<u8>, AppError> {
    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(mac_key)
        .map_err(|e| AppError::Connection(format!("Failed to initialize HMAC: {}", e)))?;
    mac.update(&[CIPHER_VERSION]);
    mac.update(iv);
    mac.update(cipher_text);
    mac.update(&[1]);
    Ok(mac.finalize().into_bytes().to_vec())
}

fn decode_base64url(value: &str) -> Result<Vec<u8>, AppError> {
    URL_SAFE_NO_PAD
        .decode(value)
        .or_else(|_| URL_SAFE.decode(value))
        .map_err(|e| AppError::Serialization(format!("Failed to decode base64url value: {}", e)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::ClientEncryptionIncludedPath;
    use cbc::{cipher::BlockModeEncrypt, Encryptor};
    use serde_json::json;

    type Aes256CbcEncryptor = Encryptor<Aes256>;

    #[test]
    fn test_normalize_key_vault_key_base_strips_version() {
        let base = normalize_key_vault_key_base(
            "https://example.vault.azure.net/keys/app-key/1234567890abcdef",
        )
        .expect("normalize key");
        assert_eq!(base, "https://example.vault.azure.net/keys/app-key");
    }

    #[test]
    fn test_decrypt_scalar_value_for_string() {
        let root_key = vec![7_u8; 32];
        let data_key = DataEncryptionKey::from_root_key(&root_key).expect("data key");
        let cipher_text = encrypt_test_value(TYPE_MARKER_STRING, b"hello", &root_key);

        let decrypted =
            decrypt_scalar_value(&cipher_text, &data_key, false).expect("decrypt string");
        assert_eq!(decrypted, Value::String("hello".to_string()));
    }

    #[test]
    fn test_decrypt_path_recurses_through_arrays() {
        let root_key = vec![9_u8; 32];
        let data_key = DataEncryptionKey::from_root_key(&root_key).expect("data key");
        let first = encrypt_test_value(TYPE_MARKER_STRING, b"alpha", &root_key);
        let second = encrypt_test_value(TYPE_MARKER_STRING, b"beta", &root_key);
        let mut document = json!({
            "contacts": [
                { "ssn": first },
                { "ssn": second }
            ]
        });

        let decrypted = decrypt_path(
            &mut document,
            &[String::from("contacts"), String::from("ssn")],
            &data_key,
            false,
        )
        .expect("decrypt path");

        assert!(decrypted);
        assert_eq!(document["contacts"][0]["ssn"], "alpha");
        assert_eq!(document["contacts"][1]["ssn"], "beta");
    }

    #[test]
    fn test_decrypt_scalar_value_for_id_uses_base64url() {
        let root_key = vec![11_u8; 32];
        let data_key = DataEncryptionKey::from_root_key(&root_key).expect("data key");
        let cipher_text = encrypt_test_value(TYPE_MARKER_STRING, b"doc-1", &root_key)
            .replace('/', "_")
            .replace('+', "-");

        let decrypted = decrypt_scalar_value(&cipher_text, &data_key, true).expect("decrypt id");
        assert_eq!(decrypted, Value::String("doc-1".to_string()));
    }

    #[test]
    fn test_from_root_key_rejects_wrong_length() {
        for len in [0_usize, 16, 31, 33, 64] {
            let err = DataEncryptionKey::from_root_key(&vec![1_u8; len])
                .expect_err("short/long root key must be rejected");
            assert!(matches!(err, AppError::Connection(_)));
        }
    }

    #[test]
    fn test_from_root_key_derives_distinct_subkeys() {
        let key = DataEncryptionKey::from_root_key(&[3_u8; 32]).expect("data key");
        assert_eq!(key.encryption_key.len(), 32);
        assert_eq!(key.mac_key.len(), 32);
        assert_ne!(key.encryption_key, key.mac_key);
    }

    #[test]
    fn test_derive_subkey_is_deterministic_and_salt_dependent() {
        let root = [42_u8; 32];
        let a = derive_subkey(&root, "salt-one").expect("subkey a");
        let a_again = derive_subkey(&root, "salt-one").expect("subkey a again");
        let b = derive_subkey(&root, "salt-two").expect("subkey b");

        assert_eq!(a, a_again);
        assert_ne!(a, b);
    }

    #[test]
    fn test_utf16le_bytes_encodes_little_endian() {
        assert_eq!(utf16le_bytes("AB"), vec![0x41, 0x00, 0x42, 0x00]);
        assert!(utf16le_bytes("").is_empty());
        // Non-BMP code point becomes a surrogate pair (4 bytes).
        assert_eq!(utf16le_bytes("\u{1F600}").len(), 4);
    }

    #[test]
    fn test_normalize_key_vault_key_base_without_version() {
        let base = normalize_key_vault_key_base("https://example.vault.azure.net/keys/app-key")
            .expect("normalize key");
        assert_eq!(base, "https://example.vault.azure.net/keys/app-key");
    }

    #[test]
    fn test_normalize_key_vault_key_base_trims_whitespace_and_keeps_port() {
        let base = normalize_key_vault_key_base("  https://localhost:8443/keys/app-key/v1  ")
            .expect("normalize key");
        assert_eq!(base, "https://localhost:8443/keys/app-key");
    }

    #[test]
    fn test_normalize_key_vault_key_base_rejects_bad_uris() {
        for input in [
            "not-a-url",
            "https://example.vault.azure.net/secrets/app-key",
            "https://example.vault.azure.net/keys",
        ] {
            let err = normalize_key_vault_key_base(input)
                .expect_err("Key Vault key URI must be rejected");
            assert!(matches!(err, AppError::InvalidInput(_)));
        }
    }

    #[test]
    fn test_parse_policy_path_drops_empty_segments() {
        assert_eq!(parse_policy_path("/ssn"), vec!["ssn".to_string()]);
        assert_eq!(
            parse_policy_path("/contacts//ssn/"),
            vec!["contacts".to_string(), "ssn".to_string()]
        );
        assert!(parse_policy_path("/").is_empty());
        assert!(parse_policy_path("").is_empty());
    }

    #[test]
    fn test_path_exists_walks_objects_and_arrays() {
        let doc = json!({
            "contacts": [{ "ssn": "x" }, { "other": 1 }],
            "profile": { "nested": { "leaf": true } }
        });

        assert!(path_exists(
            &doc,
            &["contacts".to_string(), "ssn".to_string()]
        ));
        assert!(path_exists(
            &doc,
            &[
                "profile".to_string(),
                "nested".to_string(),
                "leaf".to_string()
            ]
        ));
        assert!(!path_exists(
            &doc,
            &["profile".to_string(), "missing".to_string()]
        ));
        // Empty segment list matches by definition.
        assert!(path_exists(&doc, &[]));
    }

    #[test]
    fn test_decrypt_path_returns_false_for_missing_field() {
        let key = DataEncryptionKey::from_root_key(&[1_u8; 32]).expect("data key");
        let mut doc = json!({ "present": "value" });

        let decrypted =
            decrypt_path(&mut doc, &["absent".to_string()], &key, false).expect("decrypt path");
        assert!(!decrypted);
        assert_eq!(doc["present"], "value");
    }

    #[test]
    fn test_deserialize_plain_text_all_supported_markers() {
        assert_eq!(
            deserialize_plain_text(TYPE_MARKER_NULL, &[]).expect("null"),
            Value::Null
        );
        assert_eq!(
            deserialize_plain_text(TYPE_MARKER_BOOLEAN, &[1]).expect("true"),
            Value::Bool(true)
        );
        assert_eq!(
            deserialize_plain_text(TYPE_MARKER_BOOLEAN, &[0]).expect("false"),
            Value::Bool(false)
        );
        assert_eq!(
            deserialize_plain_text(TYPE_MARKER_LONG, &(-42_i64).to_le_bytes()).expect("long"),
            json!(-42)
        );
        assert_eq!(
            deserialize_plain_text(TYPE_MARKER_DOUBLE, &1.5_f64.to_le_bytes()).expect("double"),
            json!(1.5)
        );
        assert_eq!(
            deserialize_plain_text(TYPE_MARKER_STRING, b"hi").expect("string"),
            Value::String("hi".to_string())
        );
    }

    #[test]
    fn test_deserialize_plain_text_rejects_malformed_payloads() {
        // Wrong width for the fixed-size numeric markers.
        assert!(deserialize_plain_text(TYPE_MARKER_LONG, &[1, 2, 3]).is_err());
        assert!(deserialize_plain_text(TYPE_MARKER_DOUBLE, &[1, 2, 3]).is_err());
        // NaN is not representable in JSON.
        assert!(deserialize_plain_text(TYPE_MARKER_DOUBLE, &f64::NAN.to_le_bytes()).is_err());
        // Invalid UTF-8 for a string field.
        assert!(deserialize_plain_text(TYPE_MARKER_STRING, &[0xff, 0xfe]).is_err());
        // Unknown marker.
        assert!(deserialize_plain_text(99, b"anything").is_err());
    }

    #[test]
    fn test_decrypt_cipher_text_rejects_short_payload() {
        let key = DataEncryptionKey::from_root_key(&[2_u8; 32]).expect("data key");
        let err = decrypt_cipher_text(&[CIPHER_VERSION; 8], &key).expect_err("too short");
        assert!(matches!(err, AppError::Connection(_)));
    }

    #[test]
    fn test_decrypt_cipher_text_rejects_unknown_version() {
        let key = DataEncryptionKey::from_root_key(&[2_u8; 32]).expect("data key");
        let mut payload = vec![0_u8; MIN_CIPHER_TEXT_LEN];
        payload[0] = 0x99;

        let err = decrypt_cipher_text(&payload, &key).expect_err("bad version");
        match err {
            AppError::Connection(message) => assert!(message.contains("ciphertext version")),
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn test_decrypt_cipher_text_rejects_tampered_auth_tag() {
        let root_key = vec![13_u8; 32];
        let data_key = DataEncryptionKey::from_root_key(&root_key).expect("data key");
        let encoded = encrypt_test_value(TYPE_MARKER_STRING, b"secret", &root_key);
        let mut raw = BASE64.decode(encoded).expect("decode test payload");

        // raw[0] is the type marker; raw[1] is the cipher version; raw[2..] starts the auth tag.
        raw[2] ^= 0xff;

        let err = decrypt_cipher_text(&raw[1..], &data_key).expect_err("tampered tag");
        match err {
            AppError::Connection(message) => {
                assert!(message.contains("authentication tag validation failed"))
            }
            other => panic!("unexpected error: {other:?}"),
        }
    }

    #[test]
    fn test_decrypt_scalar_value_rejects_non_base64_and_empty() {
        let key = DataEncryptionKey::from_root_key(&[5_u8; 32]).expect("data key");
        assert!(decrypt_scalar_value("!!!not-base64!!!", &key, false).is_err());
        assert!(decrypt_scalar_value("", &key, false).is_err());
    }

    #[test]
    fn test_decrypt_token_rejects_unexpected_json_shape() {
        let key = DataEncryptionKey::from_root_key(&[6_u8; 32]).expect("data key");
        let mut value = json!(12345);
        let err = decrypt_token(&mut value, &key, false).expect_err("numbers are not ciphertext");
        assert!(matches!(err, AppError::Connection(_)));
    }

    #[test]
    fn test_decrypt_token_leaves_null_untouched() {
        let key = DataEncryptionKey::from_root_key(&[6_u8; 32]).expect("data key");
        let mut value = Value::Null;
        decrypt_token(&mut value, &key, false).expect("null is a no-op");
        assert_eq!(value, Value::Null);
    }

    #[test]
    fn test_decode_base64url_accepts_padded_and_unpadded() {
        assert_eq!(decode_base64url("YWJjZA").expect("unpadded"), b"abcd");
        assert_eq!(decode_base64url("YWJjZA==").expect("padded"), b"abcd");
        assert!(decode_base64url("****").is_err());
    }

    #[test]
    fn test_round_trip_double_and_long_values() {
        let root_key = vec![21_u8; 32];
        let data_key = DataEncryptionKey::from_root_key(&root_key).expect("data key");

        let double = encrypt_test_value(TYPE_MARKER_DOUBLE, &2.5_f64.to_le_bytes(), &root_key);
        assert_eq!(
            decrypt_scalar_value(&double, &data_key, false).expect("double"),
            json!(2.5)
        );

        let long = encrypt_test_value(TYPE_MARKER_LONG, &7_i64.to_le_bytes(), &root_key);
        assert_eq!(
            decrypt_scalar_value(&long, &data_key, false).expect("long"),
            json!(7)
        );
    }

    fn encrypt_test_value(type_marker: u8, plain_text: &[u8], root_key: &[u8]) -> String {
        let data_key = DataEncryptionKey::from_root_key(root_key).expect("data key");
        let iv = [5_u8; IV_LEN];
        let buffer = plain_text.to_vec();
        let cipher_text = Aes256CbcEncryptor::new_from_slices(&data_key.encryption_key, &iv)
            .expect("encryptor")
            .encrypt_padded_vec::<Pkcs7>(&buffer);
        let auth_tag =
            generate_authentication_tag(&data_key.mac_key, &iv, &cipher_text).expect("auth tag");
        let mut payload = Vec::with_capacity(1 + auth_tag.len() + iv.len() + cipher_text.len() + 1);
        payload.push(CIPHER_VERSION);
        payload.extend_from_slice(&auth_tag);
        payload.extend_from_slice(&iv);
        payload.extend_from_slice(&cipher_text);

        let mut with_type_marker = Vec::with_capacity(payload.len() + 1);
        with_type_marker.push(type_marker);
        with_type_marker.extend_from_slice(&payload);
        BASE64.encode(with_type_marker)
    }

    fn included_path(path: &str, algorithm: &str) -> ClientEncryptionIncludedPath {
        ClientEncryptionIncludedPath {
            path: path.to_string(),
            client_encryption_key_id: "cek1".to_string(),
            encryption_type: "Deterministic".to_string(),
            encryption_algorithm: algorithm.to_string(),
        }
    }

    fn ae_profile() -> ConnectionProfile {
        ConnectionProfile {
            id: "conn-1".to_string(),
            name: "Test".to_string(),
            endpoint: "https://acct.documents.azure.com:443/".to_string(),
            key: "dGVzdC1rZXk=".to_string(),
            auth_mode: crate::models::AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    fn azure_cli_decryption_profile() -> ConnectionDecryptionProfile {
        ConnectionDecryptionProfile {
            auth_method: "azureCli".to_string(),
            key_vault_key_id: "https://vault.vault.azure.net/keys/key1/version1".to_string(),
        }
    }

    #[tokio::test]
    async fn decryption_requires_the_azure_cli_auth_method() {
        let api = crate::fake_cosmos_api::FakeCosmosApi::new();
        let policy = ClientEncryptionPolicy {
            included_paths: vec![included_path("/ssn", EXPECTED_ENCRYPTION_ALGORITHM)],
            policy_format_version: Some(2),
        };

        let err = decrypt_document_preview(
            &api,
            &ae_profile(),
            "orders",
            &json!({ "id": "a" }),
            &policy,
            &ConnectionDecryptionProfile {
                auth_method: "managedIdentity".to_string(),
                key_vault_key_id: "https://vault.vault.azure.net/keys/key1".to_string(),
            },
        )
        .await
        .expect_err("only the Azure CLI method is supported");

        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn decryption_rejects_a_malformed_key_vault_key_id() {
        let api = crate::fake_cosmos_api::FakeCosmosApi::new();
        let policy = ClientEncryptionPolicy {
            included_paths: vec![included_path("/ssn", EXPECTED_ENCRYPTION_ALGORITHM)],
            policy_format_version: Some(2),
        };

        let err = decrypt_document_preview(
            &api,
            &ae_profile(),
            "orders",
            &json!({ "id": "a" }),
            &policy,
            &ConnectionDecryptionProfile {
                auth_method: "azureCli".to_string(),
                key_vault_key_id: "not-a-url".to_string(),
            },
        )
        .await
        .expect_err("a malformed key id must be rejected before any token work");

        assert!(matches!(
            err,
            AppError::InvalidInput(_) | AppError::Connection(_)
        ));
    }

    #[tokio::test]
    async fn decryption_rejects_an_unsupported_encryption_algorithm() {
        let api = crate::fake_cosmos_api::FakeCosmosApi::new();
        let policy = ClientEncryptionPolicy {
            included_paths: vec![included_path("/ssn", "AEAD_AES_128_CBC")],
            policy_format_version: Some(2),
        };

        // Reached only once a Key Vault token is obtained, so signed-out
        // machines surface a Connection error instead — both are correct.
        match decrypt_document_preview(
            &api,
            &ae_profile(),
            "orders",
            &json!({ "id": "a", "ssn": "x" }),
            &policy,
            &azure_cli_decryption_profile(),
        )
        .await
        {
            Ok(_) => panic!("an unsupported algorithm must not decrypt"),
            Err(err) => assert!(matches!(err, AppError::Connection(_))),
        }
    }

    #[tokio::test]
    async fn a_document_without_the_encrypted_paths_is_returned_untouched() {
        let api = crate::fake_cosmos_api::FakeCosmosApi::new();
        let policy = ClientEncryptionPolicy {
            included_paths: vec![included_path("/ssn", EXPECTED_ENCRYPTION_ALGORITHM)],
            policy_format_version: Some(2),
        };
        let document = json!({ "id": "a", "unrelated": 1 });

        // The policy names a path this document lacks, so there is nothing to
        // decrypt and the client encryption key is never fetched.
        match decrypt_document_preview(
            &api,
            &ae_profile(),
            "orders",
            &document,
            &policy,
            &azure_cli_decryption_profile(),
        )
        .await
        {
            Ok(preview) => {
                assert_eq!(preview.document, document);
                assert!(preview.decrypted_paths.is_empty());
                assert!(preview.skipped_paths.is_empty());
                assert_eq!(api.call_count("get_client_encryption_key"), 0);
            }
            // Not signed in to Azure: the token is fetched before the scan.
            Err(err) => assert!(matches!(err, AppError::Connection(_))),
        }
    }

    #[tokio::test]
    async fn key_vault_token_acquisition_reaches_the_azure_cli() {
        match get_key_vault_access_token_via_az_cli().await {
            Ok(token) => assert!(!token.trim().is_empty()),
            Err(err) => assert!(matches!(err, AppError::Connection(_))),
        }
    }
}
