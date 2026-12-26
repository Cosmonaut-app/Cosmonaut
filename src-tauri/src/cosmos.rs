use azure_core::credentials::Secret;
use azure_data_cosmos::{
    options::{BinaryEncodingOptions, ConnectionPoolOptions, Region, ServerCertificateValidation},
    AccountEndpoint, AccountReference, CosmosClient, CosmosRuntime, RoutingStrategy,
};
use std::collections::HashMap;
use std::sync::RwLock;
use tokio::sync::OnceCell;

use crate::error::AppError;
#[cfg(test)]
use crate::models::AuthMode;
use crate::models::{ConnectionProfile, CosmosCredential};

/// Thread-safe cache for CosmosDB clients.
///
/// This cache stores CosmosClient instances by connection ID to avoid
/// creating new clients for each operation. Clients are expensive to
/// create and can be safely shared across threads.
pub struct CosmosClientCache {
    clients: RwLock<HashMap<String, CosmosClient>>,
}

/// Runtime shared by every client, configured to tolerate the emulator's
/// self-signed certificate.
///
/// `RequiredUnlessEmulator` is not a blanket opt-out: the driver only skips
/// validation when the endpoint host is a known emulator host (localhost,
/// 127.0.0.1, ::1, or `AZURE_COSMOS_EMULATOR_HOST`). Production endpoints keep
/// full validation, so a single shared runtime is safe for both.
static RUNTIME: OnceCell<CosmosRuntime> = OnceCell::const_new();

async fn runtime() -> Result<CosmosRuntime, AppError> {
    RUNTIME
        .get_or_try_init(|| async {
            let pool = ConnectionPoolOptions::builder()
                .with_server_certificate_validation(
                    ServerCertificateValidation::RequiredUnlessEmulator,
                )
                .build()
                .map_err(|e| {
                    AppError::Connection(format!("Failed to configure connection pool: {}", e))
                })?;
            CosmosRuntime::builder()
                .with_connection_pool(pool)
                .build()
                .await
                .map_err(|e| {
                    AppError::Connection(format!("Failed to create Cosmos runtime: {}", e))
                })
        })
        .await
        .cloned()
}

impl Default for CosmosClientCache {
    fn default() -> Self {
        Self::new()
    }
}

impl CosmosClientCache {
    /// Creates a new empty client cache.
    pub fn new() -> Self {
        Self {
            clients: RwLock::new(HashMap::new()),
        }
    }

    /// Gets an existing client or creates a new one for the given connection profile.
    ///
    /// Uses double-checked locking to prevent race conditions where multiple
    /// threads might create duplicate clients for the same connection.
    pub async fn get_or_create(
        &self,
        profile: &ConnectionProfile,
    ) -> Result<CosmosClient, AppError> {
        // First check with read lock (fast path)
        {
            let clients = self
                .clients
                .read()
                .map_err(|e| AppError::Connection(format!("Lock poisoned: {}", e)))?;
            if let Some(client) = clients.get(&profile.id) {
                return Ok(client.clone());
            }
        }

        let endpoint: AccountEndpoint = profile.endpoint.parse().map_err(|e| {
            AppError::Connection(format!(
                "Invalid Cosmos DB endpoint '{}': {}",
                profile.endpoint, e
            ))
        })?;
        let account = match profile.credential() {
            CosmosCredential::Key(key) => {
                AccountReference::with_authentication_key(endpoint, Secret::from(key.to_string()))
            }
            CosmosCredential::EntraId => {
                AccountReference::with_credential(endpoint, crate::auth::cosmos_credential())
            }
        };
        let mut builder = CosmosClient::builder()
            .with_runtime(runtime().await?)
            // The service stores ids the SDK calls unsafe, such as ones containing `/`.
            // Rejecting them would drop documents when a container is restored or copied.
            .with_resource_name_validation(false);
        if crate::emulator::is_emulator_endpoint(&profile.endpoint) {
            // The Linux-based emulator rejects item writes in Cosmos binary JSON.
            builder = builder
                .with_binary_encoding_options(BinaryEncodingOptions::new().with_enabled(false));
        }
        let client = builder
            .build(account, RoutingStrategy::ProximityTo(Region::EAST_US))
            .await
            .map_err(|e| AppError::Connection(format!("Failed to create client: {}", e)))?;

        let mut clients = self
            .clients
            .write()
            .map_err(|e| AppError::Connection(format!("Lock poisoned: {}", e)))?;
        if let Some(client) = clients.get(&profile.id) {
            return Ok(client.clone());
        }
        clients.insert(profile.id.clone(), client.clone());
        Ok(client)
    }

    /// Removes a client from the cache.
    ///
    /// Call this when connection credentials are updated or the connection is deleted.
    pub fn evict(&self, connection_id: &str) -> Result<(), AppError> {
        let mut clients = self
            .clients
            .write()
            .map_err(|e| AppError::Connection(format!("Lock poisoned: {}", e)))?;
        clients.remove(connection_id);
        Ok(())
    }

    /// Returns the number of cached clients.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.clients.read().map(|c| c.len()).unwrap_or(0)
    }

    /// Returns true if the cache is empty.
    #[cfg(test)]
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Checks if a specific connection is cached.
    #[cfg(test)]
    pub fn contains(&self, connection_id: &str) -> bool {
        self.clients
            .read()
            .map(|c| c.contains_key(connection_id))
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn create_test_profile(id: &str) -> ConnectionProfile {
        ConnectionProfile {
            id: id.to_string(),
            name: format!("Test Connection {}", id),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: "dGVzdC1rZXk=".to_string(), // base64 encoded "test-key"
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    #[test]
    fn test_cache_new() {
        let cache = CosmosClientCache::new();
        assert!(cache.is_empty());
        assert_eq!(cache.len(), 0);
    }

    #[test]
    fn test_cache_default() {
        let cache = CosmosClientCache::default();
        assert!(cache.is_empty());
    }

    #[test]
    fn test_evict_nonexistent() {
        let cache = CosmosClientCache::new();
        // Should not error when evicting non-existent connection
        let result = cache.evict("nonexistent");
        assert!(result.is_ok());
    }

    #[test]
    fn test_contains_empty_cache() {
        let cache = CosmosClientCache::new();
        assert!(!cache.contains("any-id"));
    }

    #[tokio::test]
    async fn test_cache_evict_after_get() {
        let cache = CosmosClientCache::new();
        let profile = create_test_profile("conn-1");

        // Try to create (will fail due to invalid endpoint, but that's ok for this test)
        let _ = cache.get_or_create(&profile).await;

        // Evict should work regardless
        let result = cache.evict("conn-1");
        assert!(result.is_ok());
    }

    #[tokio::test]
    async fn test_runtime_builds_and_is_reused() {
        // A failure here means the emulator certificate policy was rejected by
        // the SDK, which would break every connection, not just emulator ones.
        runtime().await.expect("runtime should build");
        runtime().await.expect("runtime should be cached");

        // Reuse is asserted through the cell rather than by comparing the two
        // handles: `CosmosRuntime`'s Debug output includes live connection-pool
        // state, which other tests sharing this process can change between the
        // two calls, and comparing it made this test fail at random.
        assert!(
            RUNTIME.initialized(),
            "the runtime should be cached after the first build"
        );
    }

    fn profile_with_endpoint(id: &str, endpoint: &str) -> ConnectionProfile {
        ConnectionProfile {
            id: id.to_string(),
            name: id.to_string(),
            endpoint: endpoint.to_string(),
            key: "dGVzdC1rZXk=".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    /// The SDK rejects plaintext endpoints up front unless the host is a known
    /// emulator, so an `http://` emulator URL has to get past that check and
    /// fail later, when it actually tries to reach the (absent) emulator.
    #[tokio::test]
    async fn test_plaintext_emulator_endpoint_is_accepted_by_the_sdk() {
        let cache = CosmosClientCache::new();
        let profile = profile_with_endpoint("emulator", "http://localhost:8081/");

        let err = cache
            .get_or_create(&profile)
            .await
            .expect_err("no emulator is running in tests, so the fetch must fail");

        assert!(
            !err.to_string().contains("non-HTTPS"),
            "emulator endpoint must not be rejected for being plaintext: {}",
            err
        );
    }

    /// http:// is only permitted for emulator hosts, so a plaintext production
    /// endpoint must be refused rather than silently sending keys in cleartext.
    #[tokio::test]
    async fn test_plaintext_production_endpoint_is_rejected() {
        let cache = CosmosClientCache::new();
        let profile = profile_with_endpoint("plaintext", "http://acct.documents.azure.com/");

        let err = cache
            .get_or_create(&profile)
            .await
            .expect_err("plaintext production endpoints must be rejected");

        assert!(
            err.to_string().contains("non-HTTPS"),
            "expected a plaintext-endpoint rejection, got: {}",
            err
        );
    }

    #[tokio::test]
    async fn test_invalid_endpoint_error() {
        let cache = CosmosClientCache::new();
        let profile = ConnectionProfile {
            id: "test".to_string(),
            name: "Test".to_string(),
            endpoint: "not-a-valid-url".to_string(),
            key: "dGVzdC1rZXk=".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        };

        let result = cache.get_or_create(&profile).await;
        // Should fail with connection error due to invalid endpoint
        assert!(result.is_err());
    }
}
