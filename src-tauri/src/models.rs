//! Data models for the Cosmonaut Cosmos DB Explorer.
//!
//! This module defines the data structures used throughout the application
//! for connections, queries, and document operations.

use serde::{Deserialize, Serialize};

/// How a connection authenticates against the Cosmos DB data plane.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum AuthMode {
    /// Account master key, signed per request with HMAC-SHA256.
    #[default]
    Key,
    /// Microsoft Entra ID RBAC, using the Azure CLI's cached login.
    EntraId,
}

/// The credential a connection presents to Cosmos DB.
///
/// Obtained via [`ConnectionProfile::credential`] — the only place that reads
/// [`ConnectionProfile::key`], which is meaningless under
/// [`AuthMode::EntraId`] and may hold a stale value there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CosmosCredential<'a> {
    Key(&'a str),
    EntraId,
}

/// Internal connection profile containing sensitive credentials.
///
/// This struct contains the connection key and should never be sent to the frontend.
/// Use [`ConnectionInfo`] for frontend communication.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectionProfile {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    /// The primary or secondary key for the Cosmos DB account.
    /// This is sensitive data and should not be exposed to the frontend.
    ///
    /// Empty, and ignored, when `auth_mode` is [`AuthMode::EntraId`]. Read it
    /// through [`ConnectionProfile::credential`] rather than directly.
    pub key: String,
    /// How this connection authenticates. Defaults to [`AuthMode::Key`] so
    /// profiles stored before Entra ID support deserialize unchanged.
    #[serde(default)]
    pub auth_mode: AuthMode,
    /// Optional client-side decryption settings used for viewer hints and validation.
    #[serde(default)]
    pub decryption_profile: Option<ConnectionDecryptionProfile>,
    /// Optional Azure management-plane resource metadata for Monitor charts.
    #[serde(default)]
    pub azure_resource: Option<CosmosAzureResource>,
}

/// Safe connection info for the frontend (no credentials).
///
/// This is a projection of [`ConnectionProfile`] that excludes the key,
/// making it safe to serialize and send to the frontend.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConnectionInfo {
    pub id: String,
    pub name: String,
    pub endpoint: String,
    #[serde(default)]
    pub auth_mode: AuthMode,
    pub decryption_profile: Option<ConnectionDecryptionProfile>,
    pub azure_resource: Option<CosmosAzureResource>,
}

/// Optional connection-scoped settings for Cosmos Always Encrypted helpers.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ConnectionDecryptionProfile {
    pub auth_method: String,
    pub key_vault_key_id: String,
}

/// Azure resource identity for a Cosmos DB account.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CosmosAzureResource {
    pub id: String,
    pub account_name: String,
    pub resource_group: String,
    pub subscription_id: Option<String>,
}

impl ConnectionProfile {
    /// The credential this profile authenticates with.
    ///
    /// Under [`AuthMode::EntraId`] the stored key is deliberately not
    /// returned, so a leftover key from a profile that was switched to Entra
    /// ID can never be signed with.
    pub fn credential(&self) -> CosmosCredential<'_> {
        match self.auth_mode {
            AuthMode::Key => CosmosCredential::Key(&self.key),
            AuthMode::EntraId => CosmosCredential::EntraId,
        }
    }
}

impl From<&ConnectionProfile> for ConnectionInfo {
    fn from(profile: &ConnectionProfile) -> Self {
        ConnectionInfo {
            id: profile.id.clone(),
            name: profile.name.clone(),
            endpoint: profile.endpoint.clone(),
            auth_mode: profile.auth_mode,
            decryption_profile: profile.decryption_profile.clone(),
            azure_resource: profile.azure_resource.clone(),
        }
    }
}

/// Information about a Cosmos DB database.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DatabaseInfo {
    pub id: String,
}

/// Indicates where a container's throughput is configured.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ContainerThroughputSource {
    /// The container has its own offer.
    Dedicated,
    /// The container uses the database-level offer.
    SharedDatabase,
    /// No explicit offer was found at the container or database level.
    None,
}

/// Information about a Cosmos DB container.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContainerInfo {
    pub id: String,
    /// The partition key paths for this container (e.g., ["/partitionKey"]).
    pub partition_key_paths: Vec<String>,
    /// Optional client-side encryption policy declared on the container.
    pub client_encryption_policy: Option<ClientEncryptionPolicy>,
}

/// Encryption settings for a single JSON path in a container policy.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClientEncryptionIncludedPath {
    pub path: String,
    pub client_encryption_key_id: String,
    pub encryption_type: String,
    pub encryption_algorithm: String,
}

/// Container-level client-side encryption policy for Always Encrypted.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ClientEncryptionPolicy {
    pub included_paths: Vec<ClientEncryptionIncludedPath>,
    pub policy_format_version: Option<i32>,
}

impl ClientEncryptionPolicy {
    /// Parse the container's `clientEncryptionPolicy` block from raw Cosmos JSON.
    pub fn from_container_json(container_json: &serde_json::Value) -> Option<Self> {
        let policy = container_json.get("clientEncryptionPolicy")?;
        let included_paths = policy
            .get("includedPaths")
            .and_then(|value| value.as_array())
            .map(|paths| {
                paths
                    .iter()
                    .filter_map(|path| {
                        Some(ClientEncryptionIncludedPath {
                            path: path.get("path")?.as_str()?.to_string(),
                            client_encryption_key_id: path
                                .get("clientEncryptionKeyId")?
                                .as_str()?
                                .to_string(),
                            encryption_type: path.get("encryptionType")?.as_str()?.to_string(),
                            encryption_algorithm: path
                                .get("encryptionAlgorithm")?
                                .as_str()?
                                .to_string(),
                        })
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();

        if included_paths.is_empty() {
            return None;
        }

        Some(Self {
            included_paths,
            policy_format_version: policy
                .get("policyFormatVersion")
                .and_then(|value| value.as_i64())
                .map(|value| value as i32),
        })
    }
}

/// Request to execute a query against a Cosmos DB container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct QueryRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    /// The SQL query to execute.
    pub query: String,
    /// Optional partition key value for single-partition queries.
    pub partition_key_value: Option<String>,
    /// Maximum number of items to return (default: 100, max: 10000).
    pub max_items: Option<i32>,
}

/// Result of a query execution with statistics.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct QueryResult {
    /// The documents returned by the query.
    pub documents: Vec<serde_json::Value>,
    /// Number of documents returned.
    pub count: usize,
    /// Total Request Units (RU) consumed by the query.
    pub request_charge: f64,
    /// Query execution time in milliseconds.
    pub duration_ms: u128,
    /// Request Units per second throughput.
    pub ru_per_sec: f64,
    /// Detailed query diagnostics and metrics from Cosmos response headers.
    pub query_stats: QueryStats,
}

/// Detailed query metrics emitted by Cosmos DB for a single query execution.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
pub struct QueryStats {
    /// RU charge for the execution.
    pub request_charge: f64,
    /// 1-based start position of displayed results (0 when empty).
    pub showing_results_from: usize,
    /// 1-based end position of displayed results (0 when empty).
    pub showing_results_to: usize,
    /// Number of docs retrieved from the index/storage engine.
    pub retrieved_document_count: u64,
    /// Size (bytes) of retrieved docs.
    pub retrieved_document_size: u64,
    /// Number of docs output after query processing.
    pub output_document_count: u64,
    /// Size (bytes) of output docs.
    pub output_document_size: u64,
    /// Estimated number of documents served via index lookups.
    pub index_hit_document_count: u64,
    /// Time spent in index lookups (ms).
    pub index_lookup_time_ms: f64,
    /// Time spent loading documents (ms).
    pub document_load_time_ms: f64,
    /// Time spent by the query engine VM/runtime (ms).
    pub query_engine_execution_time_ms: f64,
    /// Time spent evaluating system functions (ms).
    pub system_function_execution_time_ms: f64,
    /// Time spent evaluating UDFs (ms).
    pub user_defined_function_execution_time_ms: f64,
    /// Time spent writing intermediate docs (ms).
    pub document_write_time_ms: f64,
    /// Number of backend page round trips required.
    pub round_trips: u64,
    /// Cosmos activity ID for correlation.
    pub activity_id: Option<String>,
    /// Whether more results are available (continuation token present) when execution stopped.
    pub has_more_results: bool,
}

/// Request to save a query for later reuse.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SavedQueryRequest {
    /// ID of existing query to update, or None to create new.
    pub id: Option<String>,
    pub name: String,
    pub query: String,
    pub connection_id: String,
    /// Optional database scope (None = connection-wide).
    pub database: Option<String>,
    /// Optional container scope (None = database-wide or connection-wide).
    pub container: Option<String>,
}

/// A saved query with metadata.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SavedQuery {
    pub id: String,
    pub name: String,
    pub query: String,
    pub connection_id: String,
    pub database: Option<String>,
    pub container: Option<String>,
    /// ISO 8601 timestamp of when the query was created.
    pub created_at: String,
}

/// Identifies a specific document in a container.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DocumentIdentifier {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    pub document_id: String,
    pub partition_key_value: String,
}

/// Decrypted preview payload for Always Encrypted documents.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DecryptedDocumentPreview {
    pub document: serde_json::Value,
    pub decrypted_paths: Vec<String>,
    pub skipped_paths: Vec<String>,
}

/// Identifies a container for operations.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContainerIdentifier {
    pub connection_id: String,
    pub database: String,
    pub container: String,
}

/// Result of an import operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportResult {
    pub imported_count: usize,
    pub failed_count: usize,
    pub errors: Vec<String>,
    pub request_charge: f64,
    pub duration_ms: u128,
    /// True when the user stopped the job part-way. The counts then describe
    /// what was written before the stop, not the whole input.
    #[serde(default)]
    pub aborted: bool,
    /// Where the documents were backed up, when recreating a container could not
    /// put all of them back. The file has the format `import_from_file` reads.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backup_path: Option<String>,
}

/// How a container interprets spatial data in its indexes.
///
/// Geography treats coordinates as points on the earth; Geometry treats them as a
/// flat plane. Cosmos DB defaults a container to Geography and the choice cannot
/// be inferred from the data, so an absent `geospatialConfig` means Geography.
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum GeospatialType {
    #[default]
    Geography,
    Geometry,
}

impl GeospatialType {
    /// The spelling Cosmos DB uses in `geospatialConfig.type`.
    pub fn as_cosmos_str(self) -> &'static str {
        match self {
            GeospatialType::Geography => "Geography",
            GeospatialType::Geometry => "Geometry",
        }
    }

    /// Reads the type off raw container JSON, defaulting to Geography.
    ///
    /// The comparison is case-insensitive because the value is echoed back by the
    /// service and a mismatch here would silently flip a container to Geography.
    pub fn from_container_json(container_json: &serde_json::Value) -> Self {
        match container_json["geospatialConfig"]["type"].as_str() {
            Some(value) if value.eq_ignore_ascii_case("geometry") => GeospatialType::Geometry,
            _ => GeospatialType::Geography,
        }
    }
}

/// Container settings for recreation and for the settings dialog.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContainerSettings {
    pub id: String,
    pub partition_key_paths: Vec<String>,
    /// `None` means time to live is off; `-1` means on with no default expiry.
    pub default_ttl: Option<i32>,
    pub client_encryption_policy: Option<ClientEncryptionPolicy>,
    /// "Hash" for a single partition key, "MultiHash" when hierarchical.
    pub partition_key_kind: Option<String>,
    pub partition_key_version: Option<i32>,
    #[serde(default)]
    pub geospatial_type: GeospatialType,
}

impl ContainerSettings {
    /// Projects the settings the dialog shows out of raw container JSON.
    pub fn from_container_json(id: String, container_json: &serde_json::Value) -> Self {
        let partition_key_paths = container_json["partitionKey"]["paths"]
            .as_array()
            .map(|paths| {
                paths
                    .iter()
                    .filter_map(|path| path.as_str().map(|s| s.to_string()))
                    .collect()
            })
            .unwrap_or_default();

        Self {
            id,
            partition_key_paths,
            default_ttl: container_json["defaultTtl"].as_i64().map(|v| v as i32),
            client_encryption_policy: ClientEncryptionPolicy::from_container_json(container_json),
            partition_key_kind: container_json["partitionKey"]["kind"]
                .as_str()
                .map(|s| s.to_string()),
            partition_key_version: container_json["partitionKey"]["version"]
                .as_i64()
                .map(|v| v as i32),
            geospatial_type: GeospatialType::from_container_json(container_json),
        }
    }
}

/// Request to change the settings of an existing container.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UpdateContainerSettingsRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    /// `None` turns time to live off; `-1` keeps it on with no default expiry.
    #[serde(default)]
    pub default_ttl: Option<i32>,
    #[serde(default)]
    pub geospatial_type: GeospatialType,
}

/// Smallest time to live Cosmos DB accepts, aside from the -1 "no default" marker.
pub const MIN_DEFAULT_TTL_SECONDS: i32 = 1;
/// Marks time to live as enabled with no default expiry on new documents.
pub const TTL_ON_NO_DEFAULT: i32 = -1;

impl UpdateContainerSettingsRequest {
    /// Checks the TTL against what Cosmos DB accepts.
    pub fn validate(&self) -> Result<(), String> {
        match self.default_ttl {
            None | Some(TTL_ON_NO_DEFAULT) => Ok(()),
            Some(seconds) if seconds >= MIN_DEFAULT_TTL_SECONDS => Ok(()),
            // 0 and negative values other than -1 are rejected by the service; a 0
            // in particular reads like "expire immediately" but is simply invalid.
            Some(_) => Err(format!(
                "Time to live must be -1 or at least {} second",
                MIN_DEFAULT_TTL_SECONDS
            )),
        }
    }
}

/// Container configuration summary used by database review.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ContainerConfigurationReview {
    pub id: String,
    pub partition_key_paths: Vec<String>,
    pub default_ttl: Option<i32>,
    pub throughput: Option<ThroughputConfig>,
    pub throughput_source: ContainerThroughputSource,
    pub indexing_mode: Option<String>,
    pub automatic_indexing: Option<bool>,
    pub included_path_count: usize,
    pub excluded_path_count: usize,
    pub unique_key_count: usize,
    pub client_encryption_policy: Option<ClientEncryptionPolicy>,
}

/// Database-level configuration summary including throughput sharing.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct DatabaseConfigurationReview {
    pub id: String,
    pub throughput: Option<ThroughputConfig>,
    pub container_count: usize,
    pub shared_throughput_container_count: usize,
    pub dedicated_throughput_container_count: usize,
    pub containers: Vec<ContainerConfigurationReview>,
}

/// Request for Azure Monitor usage metrics.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsageMetricsRequest {
    pub connection_id: String,
    pub database: Option<String>,
    pub container: Option<String>,
    pub timespan: String,
    pub interval: String,
    pub metrics: Vec<String>,
}

/// Request for the account-wide dashboard.
///
/// Account-scoped by design: the panels split by collection, which is the view
/// a per-database read cannot give.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountDashboardRequest {
    pub connection_id: String,
    pub timespan: String,
    pub interval: String,
}

/// Request for the load advisor's reading of a scope.
///
/// Deliberately narrower than [`UsageMetricsRequest`]: the advisor picks its own
/// metrics and dimension splits, because the findings depend on which ones came
/// back.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ClusterLoadRequest {
    pub connection_id: String,
    pub database: String,
    /// `None` reads the whole database rather than one container.
    #[serde(default)]
    pub container: Option<String>,
    pub timespan: String,
    pub interval: String,
}

/// A single Azure Monitor metric point flattened for charting.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsageMetricPoint {
    pub timestamp: String,
    pub metric: String,
    pub unit: Option<String>,
    pub total: Option<f64>,
    pub average: Option<f64>,
    pub maximum: Option<f64>,
    pub count: Option<f64>,
    pub database: Option<String>,
    pub container: Option<String>,
    pub operation: Option<String>,
    pub status_code: Option<String>,
    pub region: Option<String>,
}

/// Azure Monitor usage payload for a connection scope.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct UsageMetricsResponse {
    pub resource: CosmosAzureResource,
    pub timespan: String,
    pub interval: String,
    pub points: Vec<UsageMetricPoint>,
    /// Anything Azure Monitor would not answer. Carried so a chart of zero can
    /// say whether the account was idle or the metric could not be read —
    /// silently identical states that lead to opposite conclusions.
    #[serde(default)]
    pub notes: Vec<String>,
}

/// Container indexing policy snapshot for diagnostics and advisor workflows.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IndexingPolicySnapshot {
    pub database: String,
    pub container: String,
    pub indexing_policy: serde_json::Value,
    pub etag: Option<String>,
}

/// Request to apply a new indexing policy to an existing container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApplyIndexingPolicyRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    pub indexing_policy: serde_json::Value,
}

/// Request to recreate a container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecreateContainerRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    /// Whether to restore data after recreation.
    pub restore_data: bool,
}

/// Request to duplicate a container, optionally copying data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DuplicateContainerRequest {
    pub connection_id: String,
    pub database: String,
    pub source_container: String,
    pub target_container: String,
    /// Whether to copy data from source to target.
    pub copy_data: bool,
}

/// Request to export container to a file (streaming).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportToFileRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    pub file_path: String,
}

/// Result of a streaming export operation.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExportToFileResult {
    pub document_count: usize,
    pub file_size_bytes: u64,
    pub duration_ms: u128,
}

/// Request to import documents from a file (streaming).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportFromFileRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    pub file_path: String,
    pub partition_key_path: String,
}

/// Request to create a new database.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateDatabaseRequest {
    pub connection_id: String,
    pub database: String,
    /// Shared throughput provisioned on the database itself, split across every
    /// container in it. `None` leaves each container to provision its own.
    #[serde(default)]
    pub throughput: Option<ThroughputConfig>,
}

/// Throughput configuration for a container.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "type")]
pub enum ThroughputConfig {
    /// Fixed provisioned throughput in RU/s (400-1000000).
    #[serde(rename = "manual")]
    Manual { rus: i32 },
    /// Autoscale with maximum RU/s (1000-1000000).
    #[serde(rename = "autoscale")]
    Autoscale { max_rus: i32 },
}

/// Minimum manually provisioned throughput Cosmos DB accepts.
pub const MANUAL_MIN_RUS: i32 = 400;
/// Maximum throughput provisionable without a quota increase.
pub const MAX_RUS: i32 = 1_000_000;
/// Manual throughput is provisioned in increments of 100 RU/s.
pub const MANUAL_STEP_RUS: i32 = 100;
/// Smallest autoscale maximum; it scales down to a tenth of this.
pub const AUTOSCALE_MIN_MAX_RUS: i32 = 1_000;
/// Autoscale maximums are set in increments of 1000 RU/s.
pub const AUTOSCALE_STEP_RUS: i32 = 1_000;

impl ThroughputConfig {
    /// Checks the value against the limits Cosmos DB enforces.
    ///
    /// The frontend validates the same rules, but a command is a public entry point
    /// — rejecting here turns an out-of-range value into a clear message instead of
    /// an opaque HTTP 400 from the service.
    pub fn validate(&self) -> Result<(), String> {
        match *self {
            ThroughputConfig::Manual { rus } => {
                if rus < MANUAL_MIN_RUS {
                    return Err(format!(
                        "Throughput must be at least {} RU/s",
                        MANUAL_MIN_RUS
                    ));
                }
                if rus > MAX_RUS {
                    return Err(format!("Throughput cannot exceed {} RU/s", MAX_RUS));
                }
                if rus % MANUAL_STEP_RUS != 0 {
                    return Err(format!(
                        "Throughput must be a multiple of {} RU/s",
                        MANUAL_STEP_RUS
                    ));
                }
                Ok(())
            }
            ThroughputConfig::Autoscale { max_rus } => {
                if max_rus < AUTOSCALE_MIN_MAX_RUS {
                    return Err(format!(
                        "Autoscale maximum must be at least {} RU/s",
                        AUTOSCALE_MIN_MAX_RUS
                    ));
                }
                if max_rus > MAX_RUS {
                    return Err(format!("Autoscale maximum cannot exceed {} RU/s", MAX_RUS));
                }
                if max_rus % AUTOSCALE_STEP_RUS != 0 {
                    return Err(format!(
                        "Autoscale maximum must be a multiple of {} RU/s",
                        AUTOSCALE_STEP_RUS
                    ));
                }
                Ok(())
            }
        }
    }
}

/// Request to create a new container.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CreateContainerRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    pub partition_key_paths: Vec<String>,
    pub throughput: Option<ThroughputConfig>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn test_connection_profile_serialization() {
        let profile = ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: "test-key".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        };

        let serialized = serde_json::to_string(&profile).unwrap();
        let deserialized: ConnectionProfile = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.id, profile.id);
        assert_eq!(deserialized.name, profile.name);
        assert_eq!(deserialized.endpoint, profile.endpoint);
        assert_eq!(deserialized.key, profile.key);
    }

    #[test]
    fn test_connection_profile_debug() {
        let profile = ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: "test-key".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        };

        let debug = format!("{:?}", profile);
        assert!(debug.contains("ConnectionProfile"));
        assert!(debug.contains("test-id"));
    }

    #[test]
    fn test_connection_profile_clone() {
        let profile = ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: "test-key".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        };

        let cloned = profile.clone();
        assert_eq!(cloned.id, profile.id);
        assert_eq!(cloned.key, profile.key);
    }

    #[test]
    fn test_connection_info_no_key_leak() {
        let profile = ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: "secret-key-should-not-appear".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        };

        let info = ConnectionInfo::from(&profile);
        let serialized = serde_json::to_string(&info).unwrap();

        // Ensure the key is not in the serialized ConnectionInfo
        assert!(!serialized.contains("secret-key-should-not-appear"));

        // No field may carry the credential. Checked against the parsed field
        // names rather than the raw string, because the legitimate
        // `"auth_mode":"key"` value would trip a substring match.
        let fields: serde_json::Value = serde_json::from_str(&serialized).unwrap();
        let mut field_names: Vec<&str> = fields
            .as_object()
            .unwrap()
            .keys()
            .map(|k| k.as_str())
            .collect();
        field_names.sort_unstable();
        assert!(!field_names.contains(&"key"));
        assert_eq!(
            field_names,
            vec![
                "auth_mode",
                "azure_resource",
                "decryption_profile",
                "endpoint",
                "id",
                "name"
            ]
        );
    }

    #[test]
    fn test_profile_stored_before_entra_id_support_loads_as_key_auth() {
        // Profiles written before `auth_mode` existed have no such field.
        // They must keep working as key-auth connections without migration.
        let stored = r#"{
            "id": "legacy",
            "name": "Legacy",
            "endpoint": "https://legacy.documents.azure.com:443/",
            "key": "c3RvcmVkLWtleQ=="
        }"#;

        let profile: ConnectionProfile = serde_json::from_str(stored).unwrap();

        assert_eq!(profile.auth_mode, AuthMode::Key);
        assert_eq!(
            profile.credential(),
            CosmosCredential::Key("c3RvcmVkLWtleQ==")
        );
    }

    #[test]
    fn test_entra_id_profile_ignores_a_stale_stored_key() {
        // Switching an existing connection to Entra ID must not leave a usable
        // key behind: `credential` is the only read path and it reports EntraId.
        let profile = ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: "c3RhbGUta2V5".to_string(),
            auth_mode: AuthMode::EntraId,
            decryption_profile: None,
            azure_resource: None,
        };

        assert_eq!(profile.credential(), CosmosCredential::EntraId);
    }

    #[test]
    fn test_auth_mode_round_trips_through_storage() {
        let profile = ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: String::new(),
            auth_mode: AuthMode::EntraId,
            decryption_profile: None,
            azure_resource: None,
        };

        let serialized = serde_json::to_string(&profile).unwrap();
        assert!(serialized.contains(r#""auth_mode":"entra_id""#));

        let restored: ConnectionProfile = serde_json::from_str(&serialized).unwrap();
        assert_eq!(restored.auth_mode, AuthMode::EntraId);
    }

    #[test]
    fn test_connection_info_equality() {
        let info1 = ConnectionInfo {
            id: "test".to_string(),
            name: "Test".to_string(),
            endpoint: "https://test.com".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        };
        let info2 = info1.clone();

        assert_eq!(info1, info2);
    }

    #[test]
    fn test_database_info_equality() {
        let db1 = DatabaseInfo {
            id: "test".to_string(),
        };
        let db2 = DatabaseInfo {
            id: "test".to_string(),
        };
        let db3 = DatabaseInfo {
            id: "other".to_string(),
        };

        assert_eq!(db1, db2);
        assert_ne!(db1, db3);
    }

    #[test]
    fn test_container_info_equality() {
        let c1 = ContainerInfo {
            id: "test".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            client_encryption_policy: None,
        };
        let c2 = c1.clone();

        assert_eq!(c1, c2);
    }

    #[test]
    fn test_client_encryption_policy_from_container_json() {
        let container_json = json!({
            "clientEncryptionPolicy": {
                "includedPaths": [
                    {
                        "path": "/ssn",
                        "clientEncryptionKeyId": "dek-1",
                        "encryptionType": "Deterministic",
                        "encryptionAlgorithm": "AEAD_AES_256_CBC_HMAC_SHA256"
                    }
                ],
                "policyFormatVersion": 2
            }
        });

        let policy = ClientEncryptionPolicy::from_container_json(&container_json).unwrap();

        assert_eq!(policy.policy_format_version, Some(2));
        assert_eq!(policy.included_paths.len(), 1);
        assert_eq!(policy.included_paths[0].path, "/ssn");
        assert_eq!(policy.included_paths[0].client_encryption_key_id, "dek-1");
    }

    #[test]
    fn test_query_result_with_complex_documents() {
        let docs = vec![json!({
            "id": "1",
            "name": "Test",
            "nested": {
                "field1": "value1",
                "field2": 123
            },
            "array": [1, 2, 3]
        })];

        let result = QueryResult {
            documents: docs.clone(),
            count: docs.len(),
            request_charge: 2.5,
            duration_ms: 100,
            ru_per_sec: 25.0,

            query_stats: QueryStats::default(),
        };

        assert_eq!(result.documents[0]["nested"]["field1"], "value1");
        assert_eq!(result.documents[0]["array"][2], 3);
    }

    #[test]
    fn test_query_result_equality() {
        let result1 = QueryResult {
            documents: vec![json!({"id": "1"})],
            count: 1,
            request_charge: 2.5,
            duration_ms: 100,
            ru_per_sec: 25.0,

            query_stats: QueryStats::default(),
        };
        let result2 = result1.clone();

        assert_eq!(result1, result2);
    }

    #[test]
    fn test_container_info_multiple_partition_keys() {
        let container = ContainerInfo {
            id: "multi-pk-container".to_string(),
            partition_key_paths: vec!["/pk1".to_string(), "/pk2".to_string(), "/pk3".to_string()],
            client_encryption_policy: None,
        };

        assert_eq!(container.partition_key_paths.len(), 3);
    }

    #[test]
    fn test_container_info_empty_partition_keys() {
        let container = ContainerInfo {
            id: "no-pk".to_string(),
            partition_key_paths: vec![],
            client_encryption_policy: None,
        };

        assert!(container.partition_key_paths.is_empty());
    }

    #[test]
    fn test_query_request_with_empty_partition_key() {
        let request = QueryRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "container".to_string(),
            query: "SELECT * FROM c".to_string(),
            partition_key_value: Some("".to_string()),
            max_items: Some(50),
        };

        assert!(request.partition_key_value.is_some());
        assert_eq!(request.partition_key_value.unwrap(), "");
    }

    #[test]
    fn test_query_request_none_partition_key() {
        let request = QueryRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "container".to_string(),
            query: "SELECT * FROM c".to_string(),
            partition_key_value: None,
            max_items: None,
        };

        assert!(request.partition_key_value.is_none());
        assert!(request.max_items.is_none());
    }

    #[test]
    fn test_query_request_max_items_boundary() {
        let request = QueryRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "container".to_string(),
            query: "SELECT * FROM c".to_string(),
            partition_key_value: None,
            max_items: Some(10000),
        };

        assert_eq!(request.max_items, Some(10000));
    }

    #[test]
    fn test_saved_query_request_serialization() {
        let request = SavedQueryRequest {
            id: Some("existing-id".to_string()),
            name: "Updated Query".to_string(),
            query: "SELECT * FROM c".to_string(),
            connection_id: "conn-1".to_string(),
            database: Some("db1".to_string()),
            container: Some("c1".to_string()),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: SavedQueryRequest = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.id, request.id);
        assert_eq!(deserialized.name, request.name);
    }

    #[test]
    fn test_saved_query_request_new() {
        let request = SavedQueryRequest {
            id: None, // New query
            name: "New Query".to_string(),
            query: "SELECT TOP 10 * FROM c".to_string(),
            connection_id: "conn-1".to_string(),
            database: None,
            container: None,
        };

        assert!(request.id.is_none());
        assert!(request.database.is_none());
        assert!(request.container.is_none());
    }

    #[test]
    fn test_saved_query_equality() {
        let query1 = SavedQuery {
            id: "1".to_string(),
            name: "Test".to_string(),
            query: "SELECT * FROM c".to_string(),
            connection_id: "conn".to_string(),
            database: Some("db".to_string()),
            container: Some("coll".to_string()),
            created_at: "2026-02-07T14:00:00Z".to_string(),
        };
        let query2 = query1.clone();

        assert_eq!(query1, query2);
    }

    #[test]
    fn test_document_identifier_serialization() {
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "db1".to_string(),
            container: "c1".to_string(),
            document_id: "doc-123".to_string(),
            partition_key_value: "pk-value".to_string(),
        };

        let serialized = serde_json::to_string(&ident).unwrap();
        let deserialized: DocumentIdentifier = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.document_id, ident.document_id);
        assert_eq!(deserialized.partition_key_value, ident.partition_key_value);
    }

    #[test]
    fn test_document_identifier_equality() {
        let ident1 = DocumentIdentifier {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            document_id: "doc".to_string(),
            partition_key_value: "pk".to_string(),
        };
        let ident2 = ident1.clone();

        assert_eq!(ident1, ident2);
    }

    #[test]
    fn test_container_identifier_equality() {
        let ident1 = ContainerIdentifier {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
        };
        let ident2 = ident1.clone();

        assert_eq!(ident1, ident2);
    }

    #[test]
    fn test_import_result_serialization() {
        let result = ImportResult {
            imported_count: 100,
            failed_count: 5,
            errors: vec!["Error 1".to_string(), "Error 2".to_string()],
            request_charge: 250.5,
            duration_ms: 5000,
            aborted: false,
            backup_path: None,
        };

        let serialized = serde_json::to_string(&result).unwrap();
        let deserialized: ImportResult = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.imported_count, 100);
        assert_eq!(deserialized.failed_count, 5);
        assert_eq!(deserialized.errors.len(), 2);
    }

    #[test]
    fn test_container_settings_with_ttl() {
        let settings = ContainerSettings {
            id: "test".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            default_ttl: Some(3600),
            client_encryption_policy: None,
            partition_key_kind: None,
            partition_key_version: None,
            geospatial_type: GeospatialType::Geography,
        };

        assert_eq!(settings.default_ttl, Some(3600));
    }

    #[test]
    fn test_container_settings_without_ttl() {
        let settings = ContainerSettings {
            id: "test".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            default_ttl: None,
            client_encryption_policy: None,
            partition_key_kind: None,
            partition_key_version: None,
            geospatial_type: GeospatialType::Geography,
        };

        assert!(settings.default_ttl.is_none());
    }

    #[test]
    fn test_recreate_container_request() {
        let request = RecreateContainerRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            restore_data: true,
        };

        assert!(request.restore_data);
    }

    #[test]
    fn test_duplicate_container_request() {
        let request = DuplicateContainerRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            source_container: "source".to_string(),
            target_container: "target".to_string(),
            copy_data: true,
        };

        assert!(request.copy_data);
        assert_eq!(request.source_container, "source");
        assert_eq!(request.target_container, "target");
    }

    #[test]
    fn test_export_to_file_request_serialization() {
        let request = ExportToFileRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            file_path: "/tmp/export.json".to_string(),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: ExportToFileRequest = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.file_path, "/tmp/export.json");
    }

    #[test]
    fn test_export_to_file_result_serialization() {
        let result = ExportToFileResult {
            document_count: 10000,
            file_size_bytes: 1024 * 1024 * 100, // 100MB
            duration_ms: 30000,
        };

        let serialized = serde_json::to_string(&result).unwrap();
        let deserialized: ExportToFileResult = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.document_count, 10000);
        assert_eq!(deserialized.file_size_bytes, 104_857_600);
    }

    #[test]
    fn test_import_from_file_request_serialization() {
        let request = ImportFromFileRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            file_path: "/tmp/import.json".to_string(),
            partition_key_path: "/tenantId".to_string(),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: ImportFromFileRequest = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.file_path, "/tmp/import.json");
        assert_eq!(deserialized.partition_key_path, "/tenantId");
    }

    #[test]
    fn test_all_structs_debug() {
        // Test that all structs implement Debug
        let _ = format!(
            "{:?}",
            ConnectionProfile {
                id: "".to_string(),
                name: "".to_string(),
                endpoint: "".to_string(),
                key: "".to_string(),
                auth_mode: AuthMode::Key,
                decryption_profile: None,
                azure_resource: None,
            }
        );
        let _ = format!(
            "{:?}",
            ConnectionInfo {
                id: "".to_string(),
                name: "".to_string(),
                endpoint: "".to_string(),
                auth_mode: AuthMode::Key,
                decryption_profile: None,
                azure_resource: None,
            }
        );
        let _ = format!("{:?}", DatabaseInfo { id: "".to_string() });
        let _ = format!(
            "{:?}",
            ContainerInfo {
                id: "".to_string(),
                partition_key_paths: vec![],
                client_encryption_policy: None,
            }
        );
        let _ = format!(
            "{:?}",
            QueryRequest {
                connection_id: "".to_string(),
                database: "".to_string(),
                container: "".to_string(),
                query: "".to_string(),
                partition_key_value: None,
                max_items: None,
            }
        );
        let _ = format!(
            "{:?}",
            QueryResult {
                documents: vec![],
                count: 0,
                request_charge: 0.0,
                duration_ms: 0,
                ru_per_sec: 0.0,
                query_stats: QueryStats::default(),
            }
        );
        let _ = format!(
            "{:?}",
            SavedQueryRequest {
                id: None,
                name: "".to_string(),
                query: "".to_string(),
                connection_id: "".to_string(),
                database: None,
                container: None,
            }
        );
        let _ = format!(
            "{:?}",
            SavedQuery {
                id: "".to_string(),
                name: "".to_string(),
                query: "".to_string(),
                connection_id: "".to_string(),
                database: None,
                container: None,
                created_at: "".to_string(),
            }
        );
        let _ = format!(
            "{:?}",
            DocumentIdentifier {
                connection_id: "".to_string(),
                database: "".to_string(),
                container: "".to_string(),
                document_id: "".to_string(),
                partition_key_value: "".to_string(),
            }
        );
        let _ = format!(
            "{:?}",
            ContainerIdentifier {
                connection_id: "".to_string(),
                database: "".to_string(),
                container: "".to_string(),
            }
        );
        let _ = format!(
            "{:?}",
            ImportResult {
                imported_count: 0,
                failed_count: 0,
                errors: vec![],
                request_charge: 0.0,
                duration_ms: 0,
                aborted: false,
                backup_path: None,
            }
        );
        let _ = format!(
            "{:?}",
            ContainerSettings {
                id: "".to_string(),
                partition_key_paths: vec![],
                default_ttl: None,
                client_encryption_policy: None,
                partition_key_kind: None,
                partition_key_version: None,
                geospatial_type: GeospatialType::Geography,
            }
        );
        let _ = format!(
            "{:?}",
            RecreateContainerRequest {
                connection_id: "".to_string(),
                database: "".to_string(),
                container: "".to_string(),
                restore_data: false,
            }
        );
        let _ = format!(
            "{:?}",
            DuplicateContainerRequest {
                connection_id: "".to_string(),
                database: "".to_string(),
                source_container: "".to_string(),
                target_container: "".to_string(),
                copy_data: false,
            }
        );
        let _ = format!(
            "{:?}",
            ExportToFileRequest {
                connection_id: "".to_string(),
                database: "".to_string(),
                container: "".to_string(),
                file_path: "".to_string(),
            }
        );
        let _ = format!(
            "{:?}",
            ExportToFileResult {
                document_count: 0,
                file_size_bytes: 0,
                duration_ms: 0,
            }
        );
        let _ = format!(
            "{:?}",
            ImportFromFileRequest {
                connection_id: "".to_string(),
                database: "".to_string(),
                container: "".to_string(),
                file_path: "".to_string(),
                partition_key_path: "".to_string(),
            }
        );
        let _ = format!(
            "{:?}",
            CreateDatabaseRequest {
                connection_id: "".to_string(),
                database: "".to_string(),
                throughput: None,
            }
        );
        let _ = format!(
            "{:?}",
            CreateContainerRequest {
                connection_id: "".to_string(),
                database: "".to_string(),
                container: "".to_string(),
                partition_key_paths: vec![],
                throughput: None,
            }
        );
        let _ = format!("{:?}", ThroughputConfig::Manual { rus: 400 });
        let _ = format!("{:?}", ThroughputConfig::Autoscale { max_rus: 1000 });
    }

    #[test]
    fn throughput_validate_accepts_values_on_the_allowed_grid() {
        assert!(ThroughputConfig::Manual { rus: 400 }.validate().is_ok());
        assert!(ThroughputConfig::Manual { rus: 1_000_000 }
            .validate()
            .is_ok());
        assert!(ThroughputConfig::Autoscale { max_rus: 1000 }
            .validate()
            .is_ok());
        assert!(ThroughputConfig::Autoscale { max_rus: 4000 }
            .validate()
            .is_ok());
    }

    #[test]
    fn throughput_validate_rejects_out_of_range_values() {
        assert!(ThroughputConfig::Manual { rus: 399 }.validate().is_err());
        assert!(ThroughputConfig::Manual { rus: 1_000_100 }
            .validate()
            .is_err());
        assert!(ThroughputConfig::Autoscale { max_rus: 900 }
            .validate()
            .is_err());
        assert!(ThroughputConfig::Autoscale { max_rus: 1_000_001 }
            .validate()
            .is_err());
    }

    #[test]
    fn throughput_validate_rejects_values_between_the_allowed_steps() {
        // Cosmos DB provisions manual throughput in hundreds and autoscale maximums
        // in thousands; a value in between is rejected by the service.
        assert!(ThroughputConfig::Manual { rus: 450 }.validate().is_err());
        assert!(ThroughputConfig::Autoscale { max_rus: 4500 }
            .validate()
            .is_err());
    }

    #[test]
    fn create_database_request_defaults_throughput_to_none() {
        // Payloads from before shared throughput existed omit the field entirely.
        let request: CreateDatabaseRequest =
            serde_json::from_str(r#"{"connection_id":"conn-1","database":"orders"}"#)
                .expect("legacy payload should deserialize");
        assert!(request.throughput.is_none());
    }

    #[test]
    fn create_database_request_round_trips_shared_throughput() {
        let request = CreateDatabaseRequest {
            connection_id: "conn-1".to_string(),
            database: "orders".to_string(),
            throughput: Some(ThroughputConfig::Autoscale { max_rus: 4000 }),
        };
        let json = serde_json::to_string(&request).unwrap();
        let back: CreateDatabaseRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(
            back.throughput,
            Some(ThroughputConfig::Autoscale { max_rus: 4000 })
        );
    }

    #[test]
    fn test_create_database_request_serialization() {
        let request = CreateDatabaseRequest {
            connection_id: "conn-1".to_string(),
            database: "new-db".to_string(),
            throughput: None,
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: CreateDatabaseRequest = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.connection_id, "conn-1");
        assert_eq!(deserialized.database, "new-db");
    }

    #[test]
    fn test_create_container_request_no_throughput() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            throughput: None,
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: CreateContainerRequest = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.container, "mycoll");
        assert_eq!(deserialized.partition_key_paths, vec!["/pk"]);
        assert!(deserialized.throughput.is_none());
    }

    #[test]
    fn test_create_container_request_manual_throughput() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            throughput: Some(ThroughputConfig::Manual { rus: 400 }),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: CreateContainerRequest = serde_json::from_str(&serialized).unwrap();

        match deserialized.throughput {
            Some(ThroughputConfig::Manual { rus }) => assert_eq!(rus, 400),
            _ => panic!("Expected Manual throughput"),
        }
    }

    #[test]
    fn test_create_container_request_autoscale_throughput() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            throughput: Some(ThroughputConfig::Autoscale { max_rus: 4000 }),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: CreateContainerRequest = serde_json::from_str(&serialized).unwrap();

        match deserialized.throughput {
            Some(ThroughputConfig::Autoscale { max_rus }) => assert_eq!(max_rus, 4000),
            _ => panic!("Expected Autoscale throughput"),
        }
    }

    #[test]
    fn test_create_container_request_multiple_partition_keys() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
            partition_key_paths: vec!["/tenant".to_string(), "/user".to_string()],
            throughput: None,
        };

        assert_eq!(request.partition_key_paths.len(), 2);
        assert_eq!(request.partition_key_paths[0], "/tenant");
        assert_eq!(request.partition_key_paths[1], "/user");
    }

    #[test]
    fn test_throughput_config_tagged_serialization() {
        // Manual variant
        let manual = ThroughputConfig::Manual { rus: 800 };
        let serialized = serde_json::to_string(&manual).unwrap();
        assert!(serialized.contains("\"type\":\"manual\""));
        assert!(serialized.contains("\"rus\":800"));

        // Autoscale variant
        let autoscale = ThroughputConfig::Autoscale { max_rus: 10000 };
        let serialized = serde_json::to_string(&autoscale).unwrap();
        assert!(serialized.contains("\"type\":\"autoscale\""));
        assert!(serialized.contains("\"max_rus\":10000"));
    }

    #[test]
    fn test_throughput_config_deserialization_from_json() {
        // Deserialize manual from raw JSON (simulates frontend payload)
        let json_str = r#"{"type":"manual","rus":600}"#;
        let config: ThroughputConfig = serde_json::from_str(json_str).unwrap();
        match config {
            ThroughputConfig::Manual { rus } => assert_eq!(rus, 600),
            _ => panic!("Expected Manual"),
        }

        // Deserialize autoscale from raw JSON
        let json_str = r#"{"type":"autoscale","max_rus":5000}"#;
        let config: ThroughputConfig = serde_json::from_str(json_str).unwrap();
        match config {
            ThroughputConfig::Autoscale { max_rus } => assert_eq!(max_rus, 5000),
            _ => panic!("Expected Autoscale"),
        }
    }

    #[test]
    fn test_throughput_config_clone() {
        let manual = ThroughputConfig::Manual { rus: 400 };
        let cloned = manual.clone();
        match cloned {
            ThroughputConfig::Manual { rus } => assert_eq!(rus, 400),
            _ => panic!("Expected Manual"),
        }

        let autoscale = ThroughputConfig::Autoscale { max_rus: 2000 };
        let cloned = autoscale.clone();
        match cloned {
            ThroughputConfig::Autoscale { max_rus } => assert_eq!(max_rus, 2000),
            _ => panic!("Expected Autoscale"),
        }
    }

    #[test]
    fn test_create_database_request_clone() {
        let request = CreateDatabaseRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            throughput: None,
        };
        let cloned = request.clone();
        assert_eq!(cloned.connection_id, "conn");
        assert_eq!(cloned.database, "db");
    }

    #[test]
    fn test_create_container_request_clone() {
        let request = CreateContainerRequest {
            connection_id: "conn".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            throughput: Some(ThroughputConfig::Manual { rus: 400 }),
        };
        let cloned = request.clone();
        assert_eq!(cloned.container, "coll");
        assert!(cloned.throughput.is_some());
    }
}
