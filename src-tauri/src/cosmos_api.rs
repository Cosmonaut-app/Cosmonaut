//! The data-plane seam between commands and Azure.
//!
//! Every Cosmos DB call a command makes goes through [`CosmosApi`]. The
//! production implementation ([`LiveCosmosApi`]) forwards to [`crate::rest_api`]
//! and the Cosmos SDK; tests substitute an in-memory fake. Without this seam the
//! commands could only be exercised against a live account.
//!
//! Methods return raw data rather than finished command results, so the
//! interesting logic — pagination limits, request-charge accumulation, progress
//! reporting, validation — stays in [`crate::commands`] where it is testable.

use std::pin::Pin;
use std::sync::Arc;

use azure_data_cosmos::{models::PartitionKeyValue, PartitionKey};
use futures::stream::Stream;
#[cfg(test)]
use futures::StreamExt;

use crate::cosmos::CosmosClientCache;
use crate::error::AppError;
use crate::models::{
    ConnectionProfile, ContainerInfo, DatabaseInfo, GeospatialType, ThroughputConfig,
};
use crate::query_shape::{self, QueryShape};
use crate::rest_api::{self, ContainerDefinition};

/// One page of query results, with the response headers the caller needs.
///
/// Mirrors what the SDK exposes per page so pagination policy stays with the
/// caller rather than being decided inside the transport.
#[derive(Debug, Clone, Default)]
pub struct QueryPage {
    pub items: Vec<serde_json::Value>,
    pub request_charge: Option<f64>,
    pub activity_id: Option<String>,
    pub query_metrics: Option<String>,
    pub continuation: Option<String>,
}

impl QueryPage {
    /// A page carrying just items, as most tests want.
    #[cfg(test)]
    pub fn with_items(items: Vec<serde_json::Value>) -> Self {
        Self {
            items,
            ..Default::default()
        }
    }
}

/// A lazily-evaluated sequence of query pages.
///
/// Lazy so a caller that stops at `max_items` does not pay to drain the rest.
pub type QueryPageStream = Pin<Box<dyn Stream<Item = Result<QueryPage, AppError>> + Send>>;

/// Every Cosmos DB data-plane operation the commands perform.
#[async_trait::async_trait]
pub trait CosmosApi: Send + Sync {
    async fn list_databases(
        &self,
        profile: &ConnectionProfile,
    ) -> Result<Vec<DatabaseInfo>, AppError>;

    async fn get_database(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<serde_json::Value, AppError>;

    async fn create_database(
        &self,
        profile: &ConnectionProfile,
        database_id: &str,
        throughput: Option<&ThroughputConfig>,
    ) -> Result<(), AppError>;

    async fn delete_database(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<(), AppError>;

    async fn list_containers(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<Vec<ContainerInfo>, AppError>;

    async fn get_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<serde_json::Value, AppError>;

    async fn create_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        definition: &ContainerDefinition<'_>,
    ) -> Result<(), AppError>;

    async fn delete_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<(), AppError>;

    async fn replace_container_indexing_policy(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        existing_container: &serde_json::Value,
        indexing_policy: &serde_json::Value,
    ) -> Result<serde_json::Value, AppError>;

    /// Replaces the container with its time to live and geospatial type changed,
    /// carrying every other setting over from `existing_container`.
    async fn replace_container_settings(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        existing_container: &serde_json::Value,
        default_ttl: Option<i32>,
        geospatial_type: GeospatialType,
    ) -> Result<serde_json::Value, AppError>;

    async fn get_container_throughput(
        &self,
        profile: &ConnectionProfile,
        container_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError>;

    async fn get_resource_throughput(
        &self,
        profile: &ConnectionProfile,
        resource_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError>;

    async fn get_client_encryption_key(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        client_encryption_key_id: &str,
    ) -> Result<serde_json::Value, AppError>;

    /// Streams query results page by page.
    ///
    /// `partition_key` scopes the query to one logical partition, as the JSON
    /// components of its key; `None` runs it across the whole container.
    async fn query_documents(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        query: &str,
        partition_key: Option<Vec<serde_json::Value>>,
    ) -> Result<QueryPageStream, AppError>;

    async fn read_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<serde_json::Value, AppError>;

    /// Upserts a document, returning the request charge when the service
    /// reports one so callers can accumulate the cost of a bulk import.
    async fn upsert_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        document: &serde_json::Value,
    ) -> Result<Option<f64>, AppError>;

    /// Strict update: fails when the document does not already exist.
    async fn replace_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        document: &serde_json::Value,
    ) -> Result<(), AppError>;

    async fn delete_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<(), AppError>;

    /// Verifies an SDK client can be built for the profile.
    ///
    /// Surfaces a malformed endpoint at connection-test time rather than on
    /// the first query.
    async fn ensure_client_available(&self, profile: &ConnectionProfile) -> Result<(), AppError>;

    /// Reads Azure Monitor metrics for a Cosmos account.
    ///
    /// Part of this trait rather than a second seam because it is the only
    /// other network dependency the commands carry, and callers inject one
    /// object.
    async fn fetch_azure_monitor_metrics(
        &self,
        resource_id: &str,
        query_params: &[(&str, String)],
    ) -> Result<serde_json::Value, AppError>;

    /// Reads which metrics the account publishes and which aggregations each
    /// one supports, so a metrics request can be built from what exists.
    async fn fetch_azure_monitor_metric_definitions(
        &self,
        resource_id: &str,
    ) -> Result<serde_json::Value, AppError>;
}

/// A shareable handle to the data plane.
pub type SharedCosmosApi = Arc<dyn CosmosApi>;

/// Registers the data-plane state the commands look up.
///
/// Both the app and the test harness go through this so the two cannot register
/// different types for the same thing: managing `Arc<CosmosClientCache>` while a
/// command asks for `CosmosClientCache` is a different `TypeId`, and Tauri
/// answers that by panicking inside the command — which surfaces as a call that
/// never returns and a UI that spins forever.
pub fn manage_cosmos_state<R: tauri::Runtime, M: tauri::Manager<R>>(
    app: &M,
    clients: Arc<CosmosClientCache>,
    api: SharedCosmosApi,
) {
    app.manage(clients);
    app.manage(api);
    // Long-running jobs are cancelled through this registry, so it has to exist
    // wherever the commands do.
    app.manage(Arc::new(crate::jobs::CancellationRegistry::new()));
}

/// Builds the [`PartitionKey`] the SDK expects from its components.
///
/// Fails when there are more components than a hierarchical key can have.
fn sdk_partition_key(components: Vec<PartitionKeyValue>) -> Result<PartitionKey, AppError> {
    PartitionKey::try_from(components).map_err(|e| AppError::InvalidInput(e.to_string()))
}

/// How many pages one partition is drained for during a fan-out.
///
/// A merged aggregate has to see every document, so the drain is unbounded in
/// principle. The cap turns a runaway container into a reported error instead of
/// a request that never returns.
const FANOUT_MAX_PAGES_PER_PARTITION: usize = 50;

/// Page size used while draining a partition during a fan-out.
const FANOUT_PAGE_SIZE: usize = 1000;

/// Converts a REST page into the transport-agnostic shape callers consume.
fn page_from_raw(raw: rest_api::RawQueryPage) -> QueryPage {
    QueryPage {
        items: raw.items,
        request_charge: raw.request_charge,
        activity_id: raw.activity_id,
        query_metrics: raw.query_metrics,
        continuation: raw.continuation,
    }
}

/// Streams a query the gateway can serve on its own, page by page.
///
/// Paging is driven by the continuation token rather than being read eagerly, so
/// a caller that stops after `max_items` does not pay for the rest.
fn gateway_query_stream(
    profile: ConnectionProfile,
    database: String,
    container: String,
    query: String,
    partition_key: Option<Vec<serde_json::Value>>,
) -> QueryPageStream {
    let state = (
        Some(None::<String>),
        profile,
        database,
        container,
        query,
        partition_key,
    );

    Box::pin(futures::stream::unfold(
        state,
        |(continuation, profile, database, container, query, partition_key)| async move {
            // `None` marks the stream as finished; `Some(None)` is the first
            // request, which carries no continuation token yet.
            let token = continuation?;

            let result = rest_api::query_documents_rest(
                &profile,
                &database,
                &container,
                &query,
                &rest_api::QueryExecution {
                    partition_key: partition_key.as_deref(),
                    cross_partition: partition_key.is_none(),
                    continuation: token.as_deref(),
                    ..rest_api::QueryExecution::default()
                },
            )
            .await;

            match result {
                Ok(raw) => {
                    let next = raw.continuation.clone().map(Some);
                    Some((
                        Ok(page_from_raw(raw)),
                        (next, profile, database, container, query, partition_key),
                    ))
                }
                Err(err) => Some((
                    Err(err),
                    (None, profile, database, container, query, partition_key),
                )),
            }
        },
    ))
}

/// Runs a query against every physical partition and merges the results.
///
/// This is the client-side half of a cross-partition aggregate: each partition
/// answers for its own documents, and [`query_shape::merge`] combines those
/// partial answers into the one the caller asked for.
async fn fan_out_and_merge(
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
    query: &str,
    shape: &QueryShape,
) -> Result<QueryPage, AppError> {
    let range_ids =
        rest_api::list_partition_key_range_ids_rest(profile, database, container).await?;
    if range_ids.is_empty() {
        return Err(AppError::Cosmos(
            "Cosmos DB reported no partition key ranges for this container".to_string(),
        ));
    }

    let mut pages: Vec<Vec<serde_json::Value>> = Vec::with_capacity(range_ids.len());
    let mut total_charge = 0.0;
    let mut activity_id = None;
    let mut query_metrics = None;

    for range_id in &range_ids {
        let mut partition_items = Vec::new();
        let mut continuation: Option<String> = None;

        for _ in 0..FANOUT_MAX_PAGES_PER_PARTITION {
            let raw = rest_api::query_documents_rest(
                profile,
                database,
                container,
                query,
                &rest_api::QueryExecution {
                    partition_key_range_id: Some(range_id),
                    max_items: Some(FANOUT_PAGE_SIZE),
                    continuation: continuation.as_deref(),
                    ..rest_api::QueryExecution::default()
                },
            )
            .await?;

            if let Some(charge) = raw.request_charge {
                total_charge += charge;
            }
            if activity_id.is_none() {
                activity_id = raw.activity_id.clone();
            }
            // The metrics of the first partition are representative of the shape
            // of the work; concatenating every partition's would not parse.
            if query_metrics.is_none() {
                query_metrics = raw.query_metrics.clone();
            }

            partition_items.extend(raw.items);
            continuation = raw.continuation;
            if continuation.is_none() {
                break;
            }
        }

        if continuation.is_some() {
            return Err(AppError::Cosmos(format!(
                "Partition {} still had more results after {} pages. Narrow the query with a \
                 WHERE clause or run it against a single partition key.",
                range_id, FANOUT_MAX_PAGES_PER_PARTITION
            )));
        }

        pages.push(partition_items);
    }

    Ok(QueryPage {
        items: query_shape::merge(shape, pages),
        request_charge: Some(total_charge),
        activity_id,
        query_metrics,
        // Everything was drained to produce the merged answer, so there is
        // nothing left to continue from.
        continuation: None,
    })
}

/// The production [`CosmosApi`]: REST for metadata, SDK for documents.
pub struct LiveCosmosApi {
    clients: Arc<CosmosClientCache>,
}

impl LiveCosmosApi {
    pub fn new(clients: Arc<CosmosClientCache>) -> Self {
        Self { clients }
    }

    /// Resolves the SDK container client for a profile.
    async fn container_client(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<azure_data_cosmos::clients::ContainerClient, AppError> {
        let client = self.clients.get_or_create(profile).await?;
        client
            .database_client(database)
            .container_client(container, None)
            .await
            .map_err(|e| AppError::Cosmos(e.to_string()))
    }
}

#[async_trait::async_trait]
impl CosmosApi for LiveCosmosApi {
    async fn list_databases(
        &self,
        profile: &ConnectionProfile,
    ) -> Result<Vec<DatabaseInfo>, AppError> {
        rest_api::list_databases_rest(profile).await
    }

    async fn get_database(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<serde_json::Value, AppError> {
        rest_api::get_database_rest(profile, database).await
    }

    async fn create_database(
        &self,
        profile: &ConnectionProfile,
        database_id: &str,
        throughput: Option<&ThroughputConfig>,
    ) -> Result<(), AppError> {
        rest_api::create_database_rest(profile, database_id, throughput).await
    }

    async fn delete_database(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<(), AppError> {
        rest_api::delete_database_rest(profile, database).await
    }

    async fn list_containers(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<Vec<ContainerInfo>, AppError> {
        rest_api::list_containers_rest(profile, database).await
    }

    async fn get_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<serde_json::Value, AppError> {
        rest_api::get_container_rest(profile, database, container).await
    }

    async fn create_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        definition: &ContainerDefinition<'_>,
    ) -> Result<(), AppError> {
        rest_api::create_container_rest(profile, database, definition).await
    }

    async fn delete_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<(), AppError> {
        rest_api::delete_container_rest(profile, database, container).await
    }

    async fn replace_container_indexing_policy(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        existing_container: &serde_json::Value,
        indexing_policy: &serde_json::Value,
    ) -> Result<serde_json::Value, AppError> {
        rest_api::replace_container_indexing_policy_rest(
            profile,
            database,
            container,
            existing_container,
            indexing_policy,
        )
        .await
    }

    async fn replace_container_settings(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        existing_container: &serde_json::Value,
        default_ttl: Option<i32>,
        geospatial_type: GeospatialType,
    ) -> Result<serde_json::Value, AppError> {
        rest_api::replace_container_rest(
            profile,
            database,
            container,
            existing_container,
            &rest_api::ContainerReplaceOverrides {
                default_ttl: Some(default_ttl),
                geospatial_type: Some(geospatial_type.as_cosmos_str()),
                ..rest_api::ContainerReplaceOverrides::default()
            },
        )
        .await
    }

    async fn get_container_throughput(
        &self,
        profile: &ConnectionProfile,
        container_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        rest_api::get_container_throughput_rest(profile, container_rid).await
    }

    async fn get_resource_throughput(
        &self,
        profile: &ConnectionProfile,
        resource_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        rest_api::get_resource_throughput_rest(profile, resource_rid).await
    }

    async fn get_client_encryption_key(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        client_encryption_key_id: &str,
    ) -> Result<serde_json::Value, AppError> {
        rest_api::get_client_encryption_key_rest(profile, database, client_encryption_key_id).await
    }

    async fn query_documents(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        query: &str,
        partition_key: Option<Vec<serde_json::Value>>,
    ) -> Result<QueryPageStream, AppError> {
        let shape = query_shape::classify(query);
        let scoped_to_one_partition = partition_key.is_some();

        // A query bounded to one logical partition is executed by the backend in
        // full, aggregates included, so it needs none of the machinery below.
        if scoped_to_one_partition || shape.servable_by_gateway() {
            return Ok(gateway_query_stream(
                profile.clone(),
                database.to_string(),
                container.to_string(),
                query.to_string(),
                partition_key,
            ));
        }

        if let QueryShape::Unsupported(reason) = shape {
            return Err(AppError::InvalidInput(format!(
                "This query needs {} across partitions, which Cosmos DB cannot fan out and this \
                 client cannot merge. Run it against a single partition key, or rewrite it.",
                reason
            )));
        }

        // Everything left needs results from every physical partition combined:
        // fan the query out and merge what comes back.
        let merged = fan_out_and_merge(profile, database, container, query, &shape).await?;
        Ok(Box::pin(futures::stream::once(async move { Ok(merged) })))
    }

    async fn read_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<serde_json::Value, AppError> {
        let container_client = self.container_client(profile, database, container).await?;
        let response = container_client
            .read_item(sdk_partition_key(partition_key)?, document_id, None)
            .await
            .map_err(|e| AppError::Cosmos(e.to_string()))?;
        response
            .into_model()
            .map_err(|e| AppError::Cosmos(e.to_string()))
    }

    async fn upsert_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        document: &serde_json::Value,
    ) -> Result<Option<f64>, AppError> {
        let container_client = self.container_client(profile, database, container).await?;
        let response = container_client
            .upsert_item(
                sdk_partition_key(partition_key)?,
                document_id,
                document,
                None,
            )
            .await
            .map_err(|e| AppError::Cosmos(e.to_string()))?;
        Ok(response.headers().request_charge().map(|ru| f64::from(*ru)))
    }

    async fn replace_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        document: &serde_json::Value,
    ) -> Result<(), AppError> {
        let container_client = self.container_client(profile, database, container).await?;
        container_client
            .replace_item(
                sdk_partition_key(partition_key)?,
                document_id,
                document,
                None,
            )
            .await
            .map_err(|e| AppError::Cosmos(e.to_string()))?;
        Ok(())
    }

    async fn delete_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<(), AppError> {
        let container_client = self.container_client(profile, database, container).await?;
        container_client
            .delete_item(sdk_partition_key(partition_key)?, document_id, None)
            .await
            .map_err(|e| AppError::Cosmos(e.to_string()))?;
        Ok(())
    }

    async fn ensure_client_available(&self, profile: &ConnectionProfile) -> Result<(), AppError> {
        self.clients.get_or_create(profile).await.map(|_| ())
    }

    async fn fetch_azure_monitor_metrics(
        &self,
        resource_id: &str,
        query_params: &[(&str, String)],
    ) -> Result<serde_json::Value, AppError> {
        crate::azure_monitor::fetch_metrics(resource_id, query_params).await
    }

    async fn fetch_azure_monitor_metric_definitions(
        &self,
        resource_id: &str,
    ) -> Result<serde_json::Value, AppError> {
        crate::azure_monitor::fetch_metric_definitions(resource_id).await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AuthMode;

    /// A profile whose endpoint cannot be parsed, so SDK-backed operations
    /// fail during client construction — before any network access.
    fn unparseable_profile() -> ConnectionProfile {
        ConnectionProfile {
            id: "bad".to_string(),
            name: "Bad".to_string(),
            endpoint: "not-a-valid-url".to_string(),
            key: "dGVzdC1rZXk=".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    fn live() -> LiveCosmosApi {
        LiveCosmosApi::new(Arc::new(CosmosClientCache::new()))
    }

    #[test]
    fn a_query_page_defaults_to_items_only() {
        let page = QueryPage::with_items(vec![serde_json::json!({ "id": "a" })]);

        assert_eq!(page.items.len(), 1);
        assert!(page.request_charge.is_none());
        assert!(page.continuation.is_none());
        assert!(page.activity_id.is_none());
        assert!(page.query_metrics.is_none());
    }

    #[test]
    fn partition_key_components_convert_to_an_sdk_key() {
        // Single- and multi-component keys both round-trip into the SDK type.
        let single = sdk_partition_key(vec![PartitionKeyValue::from("tenant-a".to_string())])
            .expect("one component");
        let composite = sdk_partition_key(vec![
            PartitionKeyValue::from("tenant-a".to_string()),
            PartitionKeyValue::from(7i64),
        ])
        .expect("two components");

        assert_ne!(format!("{:?}", single), format!("{:?}", composite));
    }

    #[test]
    fn too_many_partition_key_components_are_an_input_error() {
        let components = vec![PartitionKeyValue::from("x".to_string()); 4];

        assert!(matches!(
            sdk_partition_key(components),
            Err(AppError::InvalidInput(_))
        ));
    }

    #[tokio::test]
    async fn sdk_backed_operations_fail_fast_on_an_unparseable_endpoint() {
        let api = live();
        let profile = unparseable_profile();
        let pk = || vec![PartitionKeyValue::from("tenant-a".to_string())];

        assert!(api
            .read_document(&profile, "db", "c", pk(), "doc")
            .await
            .is_err());
        assert!(api
            .upsert_document(&profile, "db", "c", pk(), "doc", &serde_json::json!({}))
            .await
            .is_err());
        assert!(api
            .replace_document(&profile, "db", "c", pk(), "doc", &serde_json::json!({}))
            .await
            .is_err());
        assert!(api
            .delete_document(&profile, "db", "c", pk(), "doc")
            .await
            .is_err());
        assert!(api.ensure_client_available(&profile).await.is_err());
    }

    #[tokio::test]
    async fn rest_backed_operations_reject_an_unusable_key_before_the_network() {
        // An un-decodable master key fails while signing, so these exercise the
        // delegation without reaching Azure.
        let mut profile = unparseable_profile();
        profile.key = "###not-base64###".to_string();
        let api = live();

        assert!(api.list_databases(&profile).await.is_err());
        assert!(api.get_database(&profile, "db").await.is_err());
        assert!(api.create_database(&profile, "db", None).await.is_err());
        assert!(api.delete_database(&profile, "db").await.is_err());
        assert!(api.list_containers(&profile, "db").await.is_err());
        assert!(api.get_container(&profile, "db", "c").await.is_err());
        assert!(api.delete_container(&profile, "db", "c").await.is_err());
        assert!(api
            .create_container(
                &profile,
                "db",
                &ContainerDefinition::new("c", &[String::from("/pk")])
            )
            .await
            .is_err());
        assert!(api
            .replace_container_indexing_policy(
                &profile,
                "db",
                "c",
                &serde_json::json!({"id":"c","partitionKey":{"paths":["/pk"],"kind":"Hash"}}),
                &serde_json::json!({"indexingMode":"consistent"})
            )
            .await
            .is_err());
        assert!(api
            .replace_container_settings(
                &profile,
                "db",
                "c",
                &serde_json::json!({"id":"c","partitionKey":{"paths":["/pk"],"kind":"Hash"}}),
                Some(-1),
                GeospatialType::Geometry
            )
            .await
            .is_err());
        assert!(api.get_container_throughput(&profile, "rid").await.is_err());
        assert!(api.get_resource_throughput(&profile, "rid").await.is_err());
        assert!(api
            .get_client_encryption_key(&profile, "db", "cek")
            .await
            .is_err());
    }

    /// Serves a fixed sequence of JSON responses from localhost, recording the
    /// path of each request.
    ///
    /// A fan-out is several requests in order — `pkranges`, then one query per
    /// partition — so a single-shot server cannot exercise it.
    async fn spawn_scripted_server(
        responses: Vec<&'static str>,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        spawn_scripted_server_with_headers(responses.into_iter().map(|body| (body, None)).collect())
            .await
    }

    /// As [`spawn_scripted_server`], with an optional continuation token per
    /// response so paging can be exercised.
    async fn spawn_scripted_server_with_headers(
        responses: Vec<(&'static str, Option<&'static str>)>,
    ) -> (String, tokio::task::JoinHandle<Vec<String>>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let endpoint = format!("http://{}", listener.local_addr().expect("local addr"));

        let handle = tokio::spawn(async move {
            let mut paths = Vec::new();

            for (body, continuation) in responses {
                let (mut socket, _) = listener.accept().await.expect("accept");

                let mut raw = Vec::new();
                let mut buffer = [0u8; 2048];
                let (head_end, content_length) = loop {
                    let read = socket.read(&mut buffer).await.expect("read request");
                    assert!(read > 0, "connection closed before the request completed");
                    raw.extend_from_slice(&buffer[..read]);
                    let text = String::from_utf8_lossy(&raw).to_string();
                    if let Some(index) = text.find("\r\n\r\n") {
                        let length = text[..index]
                            .lines()
                            .find_map(|line| {
                                let (name, value) = line.split_once(':')?;
                                name.eq_ignore_ascii_case("content-length")
                                    .then(|| value.trim().parse::<usize>().ok())?
                            })
                            .unwrap_or(0);
                        break (index + 4, length);
                    }
                };
                while raw.len() < head_end + content_length {
                    let read = socket.read(&mut buffer).await.expect("read body");
                    assert!(read > 0, "connection closed mid-body");
                    raw.extend_from_slice(&buffer[..read]);
                }

                let text = String::from_utf8_lossy(&raw).to_string();
                let path = text
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or_default()
                    .to_string();
                paths.push(path);

                let continuation_header = continuation
                    .map(|token| format!("x-ms-continuation: {}\r\n", token))
                    .unwrap_or_default();
                // One reply per socket: without `Connection: close` the client may pool the
                // connection and send the next request down one that is already closing.
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\nx-ms-request-charge: 1.5\r\n{}Content-Length: {}\r\n\r\n{}",
                    continuation_header,
                    body.len(),
                    body
                );
                socket
                    .write_all(response.as_bytes())
                    .await
                    .expect("write response");
                socket.flush().await.expect("flush response");
            }

            paths
        });

        (endpoint, handle)
    }

    fn server_profile(endpoint: &str) -> ConnectionProfile {
        ConnectionProfile {
            id: "srv".to_string(),
            name: "Server".to_string(),
            endpoint: endpoint.to_string(),
            key: "dGVzdC1rZXktdGhhdC1pcy1iYXNlNjQtZW5jb2RlZA==".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    #[tokio::test]
    async fn a_cross_partition_count_is_summed_across_partitions() {
        // The gateway refuses this shape, so the client runs it per partition
        // and adds the partial counts up.
        let (endpoint, server) = spawn_scripted_server(vec![
            r#"{"PartitionKeyRanges":[{"id":"0"},{"id":"1"}]}"#,
            r#"{"Documents":[4]}"#,
            r#"{"Documents":[6]}"#,
        ])
        .await;
        let api = live();
        let profile = server_profile(&endpoint);

        let mut pages = api
            .query_documents(
                &profile,
                "orders",
                "items",
                "SELECT VALUE COUNT(1) FROM c",
                None,
            )
            .await
            .expect("fan-out should start");
        let page = pages
            .next()
            .await
            .expect("one merged page")
            .expect("no error");

        let paths = server.await.expect("server task");
        assert_eq!(paths[0], "/dbs/orders/colls/items/pkranges");
        assert_eq!(paths.len(), 3);
        assert_eq!(page.items, vec![serde_json::json!(10)]);
        // Every partition's query charge is billed to the caller, not just the
        // last one. The pkranges lookup is a metadata read and is not included.
        assert_eq!(page.request_charge, Some(3.0));
        assert!(page.continuation.is_none());
    }

    #[tokio::test]
    async fn a_cross_partition_group_by_adds_up_each_key() {
        let (endpoint, server) = spawn_scripted_server(vec![
            r#"{"PartitionKeyRanges":[{"id":"0"},{"id":"1"}]}"#,
            r#"{"Documents":[{"value":"open","count":2}]}"#,
            r#"{"Documents":[{"value":"open","count":3},{"value":"done","count":1}]}"#,
        ])
        .await;
        let api = live();
        let profile = server_profile(&endpoint);

        let mut pages = api
            .query_documents(
                &profile,
                "orders",
                "items",
                "SELECT c.status AS value, COUNT(1) AS count FROM c GROUP BY c.status",
                None,
            )
            .await
            .expect("fan-out should start");
        let page = pages
            .next()
            .await
            .expect("one merged page")
            .expect("no error");

        server.await.expect("server task");
        assert_eq!(
            page.items,
            vec![
                serde_json::json!({ "value": "open", "count": 5 }),
                serde_json::json!({ "value": "done", "count": 1 }),
            ]
        );
    }

    #[tokio::test]
    async fn a_fan_out_reports_a_container_with_no_partition_ranges() {
        let (endpoint, server) = spawn_scripted_server(vec![r#"{"PartitionKeyRanges":[]}"#]).await;
        let api = live();
        let profile = server_profile(&endpoint);

        let Err(err) = api
            .query_documents(
                &profile,
                "orders",
                "items",
                "SELECT VALUE COUNT(1) FROM c",
                None,
            )
            .await
        else {
            panic!("a container with no ranges cannot be fanned out");
        };

        server.await.expect("server task");
        assert!(
            err.to_string().contains("partition key ranges"),
            "got {}",
            err
        );
    }

    #[tokio::test]
    async fn a_fan_out_stops_rather_than_paging_a_partition_forever() {
        // Every page comes back with a continuation token, so the drain would
        // never end; the cap turns that into a reported error.
        let mut responses: Vec<(&'static str, Option<&'static str>)> =
            vec![(r#"{"PartitionKeyRanges":[{"id":"0"}]}"#, None)];
        responses.extend(std::iter::repeat_n(
            (r#"{"Documents":[{"id":"a"}]}"#, Some("more")),
            FANOUT_MAX_PAGES_PER_PARTITION,
        ));
        let (endpoint, server) = spawn_scripted_server_with_headers(responses).await;
        let api = live();
        let profile = server_profile(&endpoint);

        let Err(err) = api
            .query_documents(
                &profile,
                "orders",
                "items",
                "SELECT * FROM c ORDER BY c._ts",
                None,
            )
            .await
        else {
            panic!("an endless partition must be reported");
        };

        server.await.expect("server task");
        assert!(err.to_string().contains("Narrow the query"), "got {}", err);
    }

    #[tokio::test]
    async fn a_fan_out_follows_continuation_tokens_within_a_partition() {
        let (endpoint, server) = spawn_scripted_server_with_headers(vec![
            (r#"{"PartitionKeyRanges":[{"id":"0"}]}"#, None),
            (r#"{"Documents":["a"]}"#, Some("page-2")),
            (r#"{"Documents":["b","a"]}"#, None),
        ])
        .await;
        let api = live();
        let profile = server_profile(&endpoint);

        let mut pages = api
            .query_documents(
                &profile,
                "orders",
                "items",
                "SELECT DISTINCT VALUE c.status FROM c",
                None,
            )
            .await
            .expect("fan-out should start");
        let page = pages
            .next()
            .await
            .expect("one merged page")
            .expect("no error");

        server.await.expect("server task");
        // Both pages of the partition are drained, and the duplicate across them
        // is collapsed by the DISTINCT merge.
        assert_eq!(
            page.items,
            vec![serde_json::json!("a"), serde_json::json!("b")]
        );
    }

    #[tokio::test]
    async fn a_gateway_query_pages_until_the_continuation_runs_out() {
        let (endpoint, server) = spawn_scripted_server_with_headers(vec![
            (r#"{"Documents":[{"id":"a"}]}"#, Some("page-2")),
            (r#"{"Documents":[{"id":"b"}]}"#, None),
        ])
        .await;
        let api = live();
        let profile = server_profile(&endpoint);

        let mut pages = api
            .query_documents(&profile, "orders", "items", "SELECT * FROM c", None)
            .await
            .expect("query should start");

        let first = pages.next().await.expect("first page").expect("no error");
        assert_eq!(first.continuation.as_deref(), Some("page-2"));
        let second = pages.next().await.expect("second page").expect("no error");
        assert!(second.continuation.is_none());
        // The stream ends once a page comes back without a token.
        assert!(pages.next().await.is_none());

        server.await.expect("server task");
    }

    #[tokio::test]
    async fn a_gateway_query_stops_streaming_after_a_failure() {
        let api = live();
        let profile = unparseable_profile();

        let mut pages = api
            .query_documents(&profile, "orders", "items", "SELECT * FROM c", None)
            .await
            .expect("query should start");

        assert!(pages.next().await.expect("one page").is_err());
        // A failed page ends the stream rather than retrying forever.
        assert!(pages.next().await.is_none());
    }

    #[tokio::test]
    async fn a_single_partition_query_goes_straight_to_the_gateway() {
        // Scoped to one logical partition, even an aggregate is executed by the
        // backend, so there is no pkranges lookup and no merging.
        let (endpoint, server) = spawn_scripted_server(vec![r#"{"Documents":[7]}"#]).await;
        let api = live();
        let profile = server_profile(&endpoint);

        let mut pages = api
            .query_documents(
                &profile,
                "orders",
                "items",
                "SELECT VALUE COUNT(1) FROM c",
                Some(vec![serde_json::json!("tenant-a")]),
            )
            .await
            .expect("query should start");
        let page = pages.next().await.expect("one page").expect("no error");

        let paths = server.await.expect("server task");
        assert_eq!(paths, vec!["/dbs/orders/colls/items/docs".to_string()]);
        assert_eq!(page.items, vec![serde_json::json!(7)]);
    }

    #[tokio::test]
    async fn a_simple_cross_partition_query_pages_through_the_gateway() {
        let (endpoint, server) = spawn_scripted_server(vec![r#"{"Documents":[{"id":"a"}]}"#]).await;
        let api = live();
        let profile = server_profile(&endpoint);

        let mut pages = api
            .query_documents(&profile, "orders", "items", "SELECT * FROM c", None)
            .await
            .expect("query should start");
        let page = pages.next().await.expect("one page").expect("no error");

        let paths = server.await.expect("server task");
        assert_eq!(paths, vec!["/dbs/orders/colls/items/docs".to_string()]);
        assert_eq!(page.items.len(), 1);
    }

    #[tokio::test]
    async fn a_query_reports_its_failure_on_the_first_page() {
        // Queries go over REST and are paged lazily, so an unusable endpoint
        // surfaces when the first page is pulled rather than at call time.
        let api = live();
        let profile = unparseable_profile();

        let mut pages = api
            .query_documents(&profile, "db", "c", "SELECT * FROM c", None)
            .await
            .expect("the stream itself is built without contacting the service");

        assert!(pages.next().await.expect("one page").is_err());
    }

    #[tokio::test]
    async fn a_query_needing_unsupported_merging_is_rejected_before_any_request() {
        let api = live();
        let profile = unparseable_profile();

        let Err(err) = api
            .query_documents(
                &profile,
                "db",
                "c",
                "SELECT VALUE AVG(c.total) FROM c",
                None,
            )
            .await
        else {
            panic!("an unmergeable cross-partition aggregate must be rejected");
        };

        assert!(matches!(err, AppError::InvalidInput(_)));
        assert!(err.to_string().contains("AVG"), "got {}", err);
    }

    #[tokio::test]
    async fn monitor_metrics_delegate_to_the_azure_monitor_module() {
        // Reaches the management plane; signed out or unauthorised both map to
        // an error rather than a panic.
        let api = live();

        if let Err(err) = api
            .fetch_azure_monitor_metrics(
                "/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/none/providers/Microsoft.DocumentDB/databaseAccounts/none",
                &[("api-version", "2018-01-01".to_string())],
            )
            .await
        {
            assert!(matches!(
                err,
                AppError::Connection(_) | AppError::Serialization(_)
            ));
        }
    }
}
