//! A read-only, no-Azure [`CosmosApi`] so a first-time user can see the app work.
//!
//! The onboarding flow can add a "Sample data" connection whose endpoint is the
//! sentinel [`SAMPLE_ENDPOINT`]. [`RoutingCosmosApi`] recognises that endpoint
//! and serves the curated data below instead of calling Azure, so someone with
//! no subscription — and nothing to connect to yet — still gets a populated
//! explorer, real documents in the viewer, and a sense of the query workbench.
//!
//! Everything here is in-memory and immutable: every write returns a friendly
//! read-only error rather than pretending to persist. The query engine is
//! deliberately trivial — it returns the whole container — because the point is
//! to show the shape of the app, not to reimplement Cosmos DB's SQL.

use std::pin::Pin;

use async_trait::async_trait;
use azure_data_cosmos::models::PartitionKeyValue;
use futures::stream;
use serde_json::{json, Value};

use crate::cosmos_api::{CosmosApi, QueryPage, QueryPageStream, SharedCosmosApi};
use crate::error::AppError;
use crate::models::{
    ConnectionProfile, ContainerInfo, DatabaseInfo, GeospatialType, ThroughputConfig,
};
use crate::rest_api::ContainerDefinition;

/// Endpoint that marks a connection as the built-in sample rather than a real account.
pub const SAMPLE_ENDPOINT: &str = "https://sample.cosmonaut.local/";

/// Stable id for the sample connection, so adding it twice is idempotent.
pub const SAMPLE_CONNECTION_ID: &str = "cosmonaut-sample-connection";

/// Name the sample connection shows under in the switcher.
pub const SAMPLE_CONNECTION_NAME: &str = "Sample data (read-only)";

/// The one database the sample serves.
const SAMPLE_DATABASE: &str = "sample-store";
const PRODUCTS: &str = "products";
const ORDERS: &str = "orders";

/// Whether an endpoint is the sample sentinel.
pub fn is_sample_endpoint(endpoint: &str) -> bool {
    endpoint
        .trim()
        .eq_ignore_ascii_case(SAMPLE_ENDPOINT.trim_end_matches('/'))
        || endpoint.trim().eq_ignore_ascii_case(SAMPLE_ENDPOINT)
}

fn read_only() -> AppError {
    AppError::InvalidInput(
        "The sample connection is read-only. Add one of your own Cosmos DB accounts to make changes."
            .to_string(),
    )
}

fn products() -> Vec<Value> {
    vec![
        json!({ "id": "p-1001", "category": "keyboards", "name": "Nebula Mechanical Keyboard", "price": 129.0, "inStock": true, "tags": ["wireless", "hot-swap"] }),
        json!({ "id": "p-1002", "category": "keyboards", "name": "Comet 60% Keyboard", "price": 89.0, "inStock": true, "tags": ["compact"] }),
        json!({ "id": "p-2001", "category": "mice", "name": "Orbit Ergonomic Mouse", "price": 59.0, "inStock": false, "tags": ["ergonomic"] }),
        json!({ "id": "p-3001", "category": "monitors", "name": "Horizon 27\" 4K Monitor", "price": 419.0, "inStock": true, "tags": ["4k", "usb-c"] }),
        json!({ "id": "p-3002", "category": "monitors", "name": "Horizon 34\" Ultrawide", "price": 649.0, "inStock": true, "tags": ["ultrawide"] }),
    ]
}

fn orders() -> Vec<Value> {
    vec![
        json!({ "id": "o-5001", "customerId": "c-42", "total": 218.0, "status": "shipped", "items": ["p-1001", "p-2001"] }),
        json!({ "id": "o-5002", "customerId": "c-42", "total": 89.0, "status": "delivered", "items": ["p-1002"] }),
        json!({ "id": "o-6001", "customerId": "c-77", "total": 419.0, "status": "processing", "items": ["p-3001"] }),
        json!({ "id": "o-6002", "customerId": "c-77", "total": 649.0, "status": "cancelled", "items": ["p-3002"] }),
    ]
}

/// The documents in a sample container, or an empty vec for an unknown one.
fn documents(container: &str) -> Vec<Value> {
    match container {
        PRODUCTS => products(),
        ORDERS => orders(),
        _ => Vec::new(),
    }
}

fn container_info(id: &str, partition_key_path: &str) -> ContainerInfo {
    ContainerInfo {
        id: id.to_string(),
        partition_key_paths: vec![partition_key_path.to_string()],
        client_encryption_policy: None,
    }
}

fn container_json(id: &str, partition_key_path: &str) -> Value {
    json!({
        "id": id,
        "partitionKey": { "paths": [partition_key_path], "kind": "Hash" },
        "_rid": format!("sample-{id}"),
        "indexingPolicy": { "automatic": true, "indexingMode": "consistent" },
    })
}

/// The curated data source behind the sample connection.
pub struct SampleCosmosApi;

impl SampleCosmosApi {
    pub fn new() -> Self {
        Self
    }
}

impl Default for SampleCosmosApi {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl CosmosApi for SampleCosmosApi {
    async fn list_databases(
        &self,
        _profile: &ConnectionProfile,
    ) -> Result<Vec<DatabaseInfo>, AppError> {
        Ok(vec![DatabaseInfo {
            id: SAMPLE_DATABASE.to_string(),
        }])
    }

    async fn get_database(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
    ) -> Result<Value, AppError> {
        Ok(json!({ "id": database, "_rid": format!("sample-{database}") }))
    }

    async fn create_database(
        &self,
        _profile: &ConnectionProfile,
        _database_id: &str,
        _throughput: Option<&ThroughputConfig>,
    ) -> Result<(), AppError> {
        Err(read_only())
    }

    async fn delete_database(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
    ) -> Result<(), AppError> {
        Err(read_only())
    }

    async fn list_containers(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
    ) -> Result<Vec<ContainerInfo>, AppError> {
        Ok(vec![
            container_info(PRODUCTS, "/category"),
            container_info(ORDERS, "/customerId"),
        ])
    }

    async fn get_container(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        container: &str,
    ) -> Result<Value, AppError> {
        match container {
            PRODUCTS => Ok(container_json(PRODUCTS, "/category")),
            ORDERS => Ok(container_json(ORDERS, "/customerId")),
            other => Err(AppError::NotFound(format!(
                "No sample container named '{other}'."
            ))),
        }
    }

    async fn create_container(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _definition: &ContainerDefinition<'_>,
    ) -> Result<(), AppError> {
        Err(read_only())
    }

    async fn delete_container(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _container: &str,
    ) -> Result<(), AppError> {
        Err(read_only())
    }

    async fn replace_container_indexing_policy(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _container: &str,
        _existing_container: &Value,
        _indexing_policy: &Value,
    ) -> Result<Value, AppError> {
        Err(read_only())
    }

    async fn replace_container_settings(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _container: &str,
        _existing_container: &Value,
        _default_ttl: Option<i32>,
        _geospatial_type: GeospatialType,
    ) -> Result<Value, AppError> {
        Err(read_only())
    }

    async fn get_container_throughput(
        &self,
        _profile: &ConnectionProfile,
        _container_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        // A plausible number so the settings view has something to render.
        Ok(Some(ThroughputConfig::Manual { rus: 400 }))
    }

    async fn get_resource_throughput(
        &self,
        _profile: &ConnectionProfile,
        _resource_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        Ok(None)
    }

    async fn get_client_encryption_key(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _client_encryption_key_id: &str,
    ) -> Result<Value, AppError> {
        Err(AppError::NotFound(
            "The sample data has no encrypted fields.".to_string(),
        ))
    }

    async fn query_documents(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        container: &str,
        _query: &str,
        _partition_key: Option<Vec<Value>>,
    ) -> Result<QueryPageStream, AppError> {
        // The sample runs no SQL: it returns the whole container so the result
        // views have real documents to render. Good enough to feel the app; not
        // a query engine.
        let page = QueryPage {
            items: documents(container),
            request_charge: Some(2.89),
            activity_id: Some("sample-activity".to_string()),
            query_metrics: None,
            continuation: None,
        };
        let stream: Pin<Box<_>> = Box::pin(stream::iter(vec![Ok(page)]));
        Ok(stream)
    }

    async fn read_document(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        container: &str,
        _partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<Value, AppError> {
        documents(container)
            .into_iter()
            .find(|doc| doc.get("id").and_then(Value::as_str) == Some(document_id))
            .ok_or_else(|| {
                AppError::NotFound(format!("No sample document with id '{document_id}'."))
            })
    }

    async fn upsert_document(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _container: &str,
        _partition_key: Vec<PartitionKeyValue>,
        _document_id: &str,
        _document: &Value,
    ) -> Result<Option<f64>, AppError> {
        Err(read_only())
    }

    async fn replace_document(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _container: &str,
        _partition_key: Vec<PartitionKeyValue>,
        _document_id: &str,
        _document: &Value,
    ) -> Result<(), AppError> {
        Err(read_only())
    }

    async fn delete_document(
        &self,
        _profile: &ConnectionProfile,
        _database: &str,
        _container: &str,
        _partition_key: Vec<PartitionKeyValue>,
        _document_id: &str,
    ) -> Result<(), AppError> {
        Err(read_only())
    }

    async fn ensure_client_available(&self, _profile: &ConnectionProfile) -> Result<(), AppError> {
        Ok(())
    }

    async fn fetch_azure_monitor_metrics(
        &self,
        _resource_id: &str,
        _query_params: &[(&str, String)],
    ) -> Result<Value, AppError> {
        Err(AppError::InvalidInput(
            "The sample connection has no Azure Monitor metrics.".to_string(),
        ))
    }

    async fn fetch_azure_monitor_metric_definitions(
        &self,
        _resource_id: &str,
    ) -> Result<Value, AppError> {
        Err(AppError::InvalidInput(
            "The sample connection has no Azure Monitor metrics.".to_string(),
        ))
    }
}

/// Dispatches each call to the sample source or the real one by the profile's endpoint.
///
/// One wrapper in one place keeps the command layer unaware that a sample source
/// exists at all: it asks for the data plane as usual, and a sample connection
/// is simply routed elsewhere.
pub struct RoutingCosmosApi {
    live: SharedCosmosApi,
    sample: SampleCosmosApi,
}

impl RoutingCosmosApi {
    pub fn new(live: SharedCosmosApi) -> Self {
        Self {
            live,
            sample: SampleCosmosApi::new(),
        }
    }

    fn route(&self, profile: &ConnectionProfile) -> &dyn CosmosApi {
        if is_sample_endpoint(&profile.endpoint) {
            &self.sample
        } else {
            self.live.as_ref()
        }
    }
}

#[async_trait]
impl CosmosApi for RoutingCosmosApi {
    async fn list_databases(
        &self,
        profile: &ConnectionProfile,
    ) -> Result<Vec<DatabaseInfo>, AppError> {
        self.route(profile).list_databases(profile).await
    }

    async fn get_database(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<Value, AppError> {
        self.route(profile).get_database(profile, database).await
    }

    async fn create_database(
        &self,
        profile: &ConnectionProfile,
        database_id: &str,
        throughput: Option<&ThroughputConfig>,
    ) -> Result<(), AppError> {
        self.route(profile)
            .create_database(profile, database_id, throughput)
            .await
    }

    async fn delete_database(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<(), AppError> {
        self.route(profile).delete_database(profile, database).await
    }

    async fn list_containers(
        &self,
        profile: &ConnectionProfile,
        database: &str,
    ) -> Result<Vec<ContainerInfo>, AppError> {
        self.route(profile).list_containers(profile, database).await
    }

    async fn get_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<Value, AppError> {
        self.route(profile)
            .get_container(profile, database, container)
            .await
    }

    async fn create_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        definition: &ContainerDefinition<'_>,
    ) -> Result<(), AppError> {
        self.route(profile)
            .create_container(profile, database, definition)
            .await
    }

    async fn delete_container(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<(), AppError> {
        self.route(profile)
            .delete_container(profile, database, container)
            .await
    }

    async fn replace_container_indexing_policy(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        existing_container: &Value,
        indexing_policy: &Value,
    ) -> Result<Value, AppError> {
        self.route(profile)
            .replace_container_indexing_policy(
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
        existing_container: &Value,
        default_ttl: Option<i32>,
        geospatial_type: GeospatialType,
    ) -> Result<Value, AppError> {
        self.route(profile)
            .replace_container_settings(
                profile,
                database,
                container,
                existing_container,
                default_ttl,
                geospatial_type,
            )
            .await
    }

    async fn get_container_throughput(
        &self,
        profile: &ConnectionProfile,
        container_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        self.route(profile)
            .get_container_throughput(profile, container_rid)
            .await
    }

    async fn get_resource_throughput(
        &self,
        profile: &ConnectionProfile,
        resource_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        self.route(profile)
            .get_resource_throughput(profile, resource_rid)
            .await
    }

    async fn get_client_encryption_key(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        client_encryption_key_id: &str,
    ) -> Result<Value, AppError> {
        self.route(profile)
            .get_client_encryption_key(profile, database, client_encryption_key_id)
            .await
    }

    async fn query_documents(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        query: &str,
        partition_key: Option<Vec<Value>>,
    ) -> Result<QueryPageStream, AppError> {
        self.route(profile)
            .query_documents(profile, database, container, query, partition_key)
            .await
    }

    async fn read_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<Value, AppError> {
        self.route(profile)
            .read_document(profile, database, container, partition_key, document_id)
            .await
    }

    async fn upsert_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        document: &Value,
    ) -> Result<Option<f64>, AppError> {
        self.route(profile)
            .upsert_document(
                profile,
                database,
                container,
                partition_key,
                document_id,
                document,
            )
            .await
    }

    async fn replace_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        document: &Value,
    ) -> Result<(), AppError> {
        self.route(profile)
            .replace_document(
                profile,
                database,
                container,
                partition_key,
                document_id,
                document,
            )
            .await
    }

    async fn delete_document(
        &self,
        profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<(), AppError> {
        self.route(profile)
            .delete_document(profile, database, container, partition_key, document_id)
            .await
    }

    async fn ensure_client_available(&self, profile: &ConnectionProfile) -> Result<(), AppError> {
        self.route(profile).ensure_client_available(profile).await
    }

    async fn fetch_azure_monitor_metrics(
        &self,
        resource_id: &str,
        query_params: &[(&str, String)],
    ) -> Result<Value, AppError> {
        // No profile here; Azure Monitor is only ever asked for a real account.
        self.live
            .fetch_azure_monitor_metrics(resource_id, query_params)
            .await
    }

    async fn fetch_azure_monitor_metric_definitions(
        &self,
        resource_id: &str,
    ) -> Result<Value, AppError> {
        self.live
            .fetch_azure_monitor_metric_definitions(resource_id)
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_profile() -> ConnectionProfile {
        ConnectionProfile {
            id: SAMPLE_CONNECTION_ID.to_string(),
            name: SAMPLE_CONNECTION_NAME.to_string(),
            endpoint: SAMPLE_ENDPOINT.to_string(),
            key: String::new(),
            auth_mode: crate::models::AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    #[test]
    fn recognises_the_sample_endpoint_regardless_of_trailing_slash_or_case() {
        assert!(is_sample_endpoint(SAMPLE_ENDPOINT));
        assert!(is_sample_endpoint("https://sample.cosmonaut.local"));
        assert!(is_sample_endpoint("HTTPS://SAMPLE.COSMONAUT.LOCAL/"));
        assert!(!is_sample_endpoint(
            "https://my-account.documents.azure.com/"
        ));
    }

    #[tokio::test]
    async fn serves_a_database_with_two_populated_containers() {
        let api = SampleCosmosApi::new();
        let profile = sample_profile();

        let databases = api.list_databases(&profile).await.unwrap();
        assert_eq!(databases.len(), 1);

        let containers = api
            .list_containers(&profile, SAMPLE_DATABASE)
            .await
            .unwrap();
        let names: Vec<&str> = containers.iter().map(|c| c.id.as_str()).collect();
        assert!(names.contains(&PRODUCTS) && names.contains(&ORDERS));
    }

    #[tokio::test]
    async fn a_query_returns_the_whole_container_with_a_request_charge() {
        use futures::StreamExt;

        let api = SampleCosmosApi::new();
        let mut stream = api
            .query_documents(
                &sample_profile(),
                SAMPLE_DATABASE,
                PRODUCTS,
                "SELECT * FROM c",
                None,
            )
            .await
            .unwrap();

        let page = stream.next().await.unwrap().unwrap();
        assert_eq!(page.items.len(), products().len());
        assert!(page.request_charge.is_some());
        assert!(stream.next().await.is_none());
    }

    #[tokio::test]
    async fn a_document_can_be_read_by_id() {
        let api = SampleCosmosApi::new();
        let doc = api
            .read_document(
                &sample_profile(),
                SAMPLE_DATABASE,
                PRODUCTS,
                vec![],
                "p-1001",
            )
            .await
            .unwrap();
        assert_eq!(
            doc.get("name").and_then(Value::as_str),
            Some("Nebula Mechanical Keyboard")
        );

        let missing = api
            .read_document(&sample_profile(), SAMPLE_DATABASE, PRODUCTS, vec![], "nope")
            .await;
        assert!(missing.is_err());
    }

    #[tokio::test]
    async fn every_write_is_refused_as_read_only() {
        let api = SampleCosmosApi::new();
        let profile = sample_profile();

        assert!(api.create_database(&profile, "x", None).await.is_err());
        assert!(api.delete_database(&profile, "x").await.is_err());
        assert!(api
            .upsert_document(
                &profile,
                SAMPLE_DATABASE,
                PRODUCTS,
                vec![],
                "p-1001",
                &json!({})
            )
            .await
            .is_err());
        assert!(api
            .delete_document(&profile, SAMPLE_DATABASE, PRODUCTS, vec![], "p-1001")
            .await
            .is_err());
    }
}
