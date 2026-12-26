//! An in-memory [`CosmosApi`] for testing commands without Azure.
//!
//! Each operation is backed by a scriptable slot: tests seed the response they
//! want (or an error) and afterwards inspect [`FakeCosmosApi::calls`] to assert
//! what the command actually asked for.

#![cfg(test)]

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use azure_data_cosmos::models::PartitionKeyValue;
use futures::stream;

use crate::cosmos_api::{CosmosApi, QueryPage, QueryPageStream};
use crate::error::AppError;
use crate::models::{
    ConnectionProfile, ContainerInfo, DatabaseInfo, GeospatialType, ThroughputConfig,
};
use crate::rest_api::ContainerDefinition;

/// A recorded call, used to assert what a command requested.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedCall {
    pub operation: String,
    pub args: Vec<String>,
}

impl RecordedCall {
    fn new(operation: &str, args: Vec<String>) -> Self {
        Self {
            operation: operation.to_string(),
            args,
        }
    }
}

/// A scripted outcome for one operation.
enum Outcome<T> {
    Value(T),
    Error(AppError),
}

impl<T: Clone> Outcome<T> {
    fn get(&self) -> Result<T, AppError> {
        match self {
            Outcome::Value(value) => Ok(value.clone()),
            Outcome::Error(err) => Err(err.clone()),
        }
    }
}

/// Called with the document id on every upsert.
type UpsertHook = Arc<dyn Fn(&str) + Send + Sync>;

/// Mutable state behind the fake, shared with the test that created it.
#[derive(Default)]
struct FakeState {
    calls: Vec<RecordedCall>,
    databases: Option<Outcome<Vec<DatabaseInfo>>>,
    containers: Option<Outcome<Vec<ContainerInfo>>>,
    database_json: Option<Outcome<serde_json::Value>>,
    container_json: HashMap<String, Outcome<serde_json::Value>>,
    default_container_json: Option<Outcome<serde_json::Value>>,
    throughput: Option<Outcome<Option<ThroughputConfig>>>,
    resource_throughput: Option<Outcome<Option<ThroughputConfig>>>,
    encryption_key: Option<Outcome<serde_json::Value>>,
    indexing_policy_result: Option<Outcome<serde_json::Value>>,
    query_pages: Option<Result<Vec<QueryPage>, AppError>>,
    document: Option<Outcome<serde_json::Value>>,
    upsert_result: Option<Result<Option<f64>, AppError>>,
    /// Per-document-id upsert outcomes, so partial-failure imports are testable.
    upsert_by_id: HashMap<String, Result<Option<f64>, AppError>>,
    /// Runs on every upsert, letting a test act between documents — cancelling a
    /// running import, for instance.
    upsert_hook: Option<UpsertHook>,
    replace_result: Option<Result<(), AppError>>,
    delete_document_result: Option<Result<(), AppError>>,
    create_database_result: Option<Result<(), AppError>>,
    delete_database_result: Option<Result<(), AppError>>,
    create_container_result: Option<Result<(), AppError>>,
    delete_container_result: Option<Result<(), AppError>>,
    replace_container_settings_result: Option<Result<serde_json::Value, AppError>>,
    ensure_client_result: Option<Result<(), AppError>>,
    monitor_metrics: Option<Outcome<serde_json::Value>>,
    monitor_metric_definitions: Option<Outcome<serde_json::Value>>,
}

/// Scriptable [`CosmosApi`] test double.
///
/// The full scripting surface is kept even where no test currently uses a
/// given setter — the value of a shared double is that the next test does not
/// have to extend it.
#[allow(dead_code)]
#[derive(Clone, Default)]
pub struct FakeCosmosApi {
    state: Arc<Mutex<FakeState>>,
}

/// Default when a test did not script an operation it turns out to need.
///
/// Failing loudly beats silently returning empty data, which would make a test
/// pass for the wrong reason.
fn unscripted(operation: &str) -> AppError {
    AppError::Cosmos(format!(
        "FakeCosmosApi: `{}` was called but no response was scripted",
        operation
    ))
}

#[allow(dead_code)]
impl FakeCosmosApi {
    pub fn new() -> Self {
        Self::default()
    }

    fn record(&self, operation: &str, args: Vec<String>) {
        self.state
            .lock()
            .unwrap()
            .calls
            .push(RecordedCall::new(operation, args));
    }

    /// Every call the fake received, in order.
    pub fn calls(&self) -> Vec<RecordedCall> {
        self.state.lock().unwrap().calls.clone()
    }

    /// The operation names received, in order.
    pub fn operations(&self) -> Vec<String> {
        self.calls().into_iter().map(|c| c.operation).collect()
    }

    /// How many times `operation` was called.
    pub fn call_count(&self, operation: &str) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.operation == operation)
            .count()
    }

    /// The arguments of the first call to `operation`.
    pub fn args_for(&self, operation: &str) -> Option<Vec<String>> {
        self.calls()
            .into_iter()
            .find(|c| c.operation == operation)
            .map(|c| c.args)
    }

    // --- scripting helpers -------------------------------------------------

    pub fn with_databases(self, databases: Vec<&str>) -> Self {
        self.state.lock().unwrap().databases = Some(Outcome::Value(
            databases
                .into_iter()
                .map(|id| DatabaseInfo { id: id.to_string() })
                .collect(),
        ));
        self
    }

    pub fn with_databases_error(self, err: AppError) -> Self {
        self.state.lock().unwrap().databases = Some(Outcome::Error(err));
        self
    }

    pub fn with_containers(self, containers: Vec<ContainerInfo>) -> Self {
        self.state.lock().unwrap().containers = Some(Outcome::Value(containers));
        self
    }

    pub fn with_containers_error(self, err: AppError) -> Self {
        self.state.lock().unwrap().containers = Some(Outcome::Error(err));
        self
    }

    pub fn with_database_json(self, value: serde_json::Value) -> Self {
        self.state.lock().unwrap().database_json = Some(Outcome::Value(value));
        self
    }

    /// Scripts the JSON returned for every container read.
    pub fn with_container_json(self, value: serde_json::Value) -> Self {
        self.state.lock().unwrap().default_container_json = Some(Outcome::Value(value));
        self
    }

    /// Scripts the JSON returned for one specific container.
    pub fn with_container_json_for(self, container: &str, value: serde_json::Value) -> Self {
        self.state
            .lock()
            .unwrap()
            .container_json
            .insert(container.to_string(), Outcome::Value(value));
        self
    }

    pub fn with_container_json_error(self, err: AppError) -> Self {
        self.state.lock().unwrap().default_container_json = Some(Outcome::Error(err));
        self
    }

    pub fn with_container_throughput(self, throughput: Option<ThroughputConfig>) -> Self {
        self.state.lock().unwrap().throughput = Some(Outcome::Value(throughput));
        self
    }

    pub fn with_resource_throughput(self, throughput: Option<ThroughputConfig>) -> Self {
        self.state.lock().unwrap().resource_throughput = Some(Outcome::Value(throughput));
        self
    }

    pub fn with_encryption_key(self, value: serde_json::Value) -> Self {
        self.state.lock().unwrap().encryption_key = Some(Outcome::Value(value));
        self
    }

    pub fn with_indexing_policy_result(self, value: serde_json::Value) -> Self {
        self.state.lock().unwrap().indexing_policy_result = Some(Outcome::Value(value));
        self
    }

    pub fn with_replace_container_settings_result(
        self,
        result: Result<serde_json::Value, AppError>,
    ) -> Self {
        self.state.lock().unwrap().replace_container_settings_result = Some(result);
        self
    }

    /// Scripts query results as a single page.
    pub fn with_documents(self, documents: Vec<serde_json::Value>) -> Self {
        self.with_query_pages(vec![QueryPage::with_items(documents)])
    }

    /// Scripts query results as explicit pages, for pagination behaviour.
    pub fn with_query_pages(self, pages: Vec<QueryPage>) -> Self {
        self.state.lock().unwrap().query_pages = Some(Ok(pages));
        self
    }

    pub fn with_query_error(self, err: AppError) -> Self {
        self.state.lock().unwrap().query_pages = Some(Err(err));
        self
    }

    pub fn with_document(self, document: serde_json::Value) -> Self {
        self.state.lock().unwrap().document = Some(Outcome::Value(document));
        self
    }

    pub fn with_document_error(self, err: AppError) -> Self {
        self.state.lock().unwrap().document = Some(Outcome::Error(err));
        self
    }

    pub fn with_upsert_charge(self, charge: Option<f64>) -> Self {
        self.state.lock().unwrap().upsert_result = Some(Ok(charge));
        self
    }

    pub fn with_upsert_error(self, err: AppError) -> Self {
        self.state.lock().unwrap().upsert_result = Some(Err(err));
        self
    }

    /// Runs `hook` with the document id on every upsert, before the scripted
    /// outcome is returned.
    pub fn with_upsert_hook(self, hook: impl Fn(&str) + Send + Sync + 'static) -> Self {
        self.state.lock().unwrap().upsert_hook = Some(Arc::new(hook));
        self
    }

    /// Scripts the outcome for one document id, overriding the general result.
    pub fn with_upsert_error_for(self, document_id: &str, err: AppError) -> Self {
        self.state
            .lock()
            .unwrap()
            .upsert_by_id
            .insert(document_id.to_string(), Err(err));
        self
    }

    pub fn with_replace_result(self, result: Result<(), AppError>) -> Self {
        self.state.lock().unwrap().replace_result = Some(result);
        self
    }

    pub fn with_delete_document_result(self, result: Result<(), AppError>) -> Self {
        self.state.lock().unwrap().delete_document_result = Some(result);
        self
    }

    pub fn with_create_database_result(self, result: Result<(), AppError>) -> Self {
        self.state.lock().unwrap().create_database_result = Some(result);
        self
    }

    pub fn with_delete_database_result(self, result: Result<(), AppError>) -> Self {
        self.state.lock().unwrap().delete_database_result = Some(result);
        self
    }

    pub fn with_create_container_result(self, result: Result<(), AppError>) -> Self {
        self.state.lock().unwrap().create_container_result = Some(result);
        self
    }

    pub fn with_delete_container_result(self, result: Result<(), AppError>) -> Self {
        self.state.lock().unwrap().delete_container_result = Some(result);
        self
    }

    pub fn with_ensure_client_result(self, result: Result<(), AppError>) -> Self {
        self.state.lock().unwrap().ensure_client_result = Some(result);
        self
    }

    pub fn with_monitor_metrics(self, value: serde_json::Value) -> Self {
        self.state.lock().unwrap().monitor_metrics = Some(Outcome::Value(value));
        self
    }

    pub fn with_monitor_metric_definitions(self, value: serde_json::Value) -> Self {
        self.state.lock().unwrap().monitor_metric_definitions = Some(Outcome::Value(value));
        self
    }

    pub fn with_monitor_error(self, err: AppError) -> Self {
        self.state.lock().unwrap().monitor_metrics = Some(Outcome::Error(err));
        self
    }
}

/// Renders partition key components as a stable string for assertions.
fn describe_partition_key(components: &[PartitionKeyValue]) -> String {
    format!("{:?}", components)
}

/// Queries carry their key as JSON, since they are executed over REST.
fn describe_query_partition_key(components: &[serde_json::Value]) -> String {
    serde_json::Value::Array(components.to_vec()).to_string()
}

#[async_trait::async_trait]
impl CosmosApi for FakeCosmosApi {
    async fn list_databases(
        &self,
        profile: &ConnectionProfile,
    ) -> Result<Vec<DatabaseInfo>, AppError> {
        self.record("list_databases", vec![profile.id.clone()]);
        self.state
            .lock()
            .unwrap()
            .databases
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("list_databases")))
    }

    async fn get_database(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
    ) -> Result<serde_json::Value, AppError> {
        self.record("get_database", vec![database.to_string()]);
        self.state
            .lock()
            .unwrap()
            .database_json
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("get_database")))
    }

    async fn create_database(
        &self,
        _profile: &ConnectionProfile,
        database_id: &str,
        throughput: Option<&ThroughputConfig>,
    ) -> Result<(), AppError> {
        // The throughput is recorded as a formatted argument so tests can assert the
        // database was created with shared throughput, not just with the right name.
        self.record(
            "create_database",
            vec![database_id.to_string(), format!("{:?}", throughput)],
        );
        let mut state = self.state.lock().unwrap();
        state.create_database_result.take().unwrap_or(Ok(()))
    }

    async fn delete_database(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
    ) -> Result<(), AppError> {
        self.record("delete_database", vec![database.to_string()]);
        let mut state = self.state.lock().unwrap();
        state.delete_database_result.take().unwrap_or(Ok(()))
    }

    async fn list_containers(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
    ) -> Result<Vec<ContainerInfo>, AppError> {
        self.record("list_containers", vec![database.to_string()]);
        self.state
            .lock()
            .unwrap()
            .containers
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("list_containers")))
    }

    async fn get_container(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<serde_json::Value, AppError> {
        self.record(
            "get_container",
            vec![database.to_string(), container.to_string()],
        );
        let state = self.state.lock().unwrap();
        state
            .container_json
            .get(container)
            .or(state.default_container_json.as_ref())
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("get_container")))
    }

    async fn create_container(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        definition: &ContainerDefinition<'_>,
    ) -> Result<(), AppError> {
        self.record(
            "create_container",
            vec![database.to_string(), definition.container_id.to_string()],
        );
        let mut state = self.state.lock().unwrap();
        state.create_container_result.take().unwrap_or(Ok(()))
    }

    async fn delete_container(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
    ) -> Result<(), AppError> {
        self.record(
            "delete_container",
            vec![database.to_string(), container.to_string()],
        );
        let mut state = self.state.lock().unwrap();
        state.delete_container_result.take().unwrap_or(Ok(()))
    }

    async fn replace_container_indexing_policy(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
        _existing_container: &serde_json::Value,
        indexing_policy: &serde_json::Value,
    ) -> Result<serde_json::Value, AppError> {
        self.record(
            "replace_container_indexing_policy",
            vec![
                database.to_string(),
                container.to_string(),
                indexing_policy.to_string(),
            ],
        );
        self.state
            .lock()
            .unwrap()
            .indexing_policy_result
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Ok(indexing_policy.clone()))
    }

    async fn replace_container_settings(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
        existing_container: &serde_json::Value,
        default_ttl: Option<i32>,
        geospatial_type: GeospatialType,
    ) -> Result<serde_json::Value, AppError> {
        self.record(
            "replace_container_settings",
            vec![
                database.to_string(),
                container.to_string(),
                format!("{:?}", default_ttl),
                format!("{:?}", geospatial_type),
            ],
        );

        let mut state = self.state.lock().unwrap();
        if let Some(result) = state.replace_container_settings_result.take() {
            return result;
        }

        // Default to what the service does: echo the container back with the new
        // settings applied, so a caller reading the response sees its own edit.
        let mut updated = existing_container.clone();
        match default_ttl {
            Some(ttl) => updated["defaultTtl"] = serde_json::json!(ttl),
            None => {
                if let Some(object) = updated.as_object_mut() {
                    object.remove("defaultTtl");
                }
            }
        }
        updated["geospatialConfig"] = serde_json::json!({
            "type": geospatial_type.as_cosmos_str(),
        });
        Ok(updated)
    }

    async fn get_container_throughput(
        &self,
        _profile: &ConnectionProfile,
        container_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        self.record("get_container_throughput", vec![container_rid.to_string()]);
        self.state
            .lock()
            .unwrap()
            .throughput
            .as_ref()
            .map(|o| o.get())
            .unwrap_or(Ok(None))
    }

    async fn get_resource_throughput(
        &self,
        _profile: &ConnectionProfile,
        resource_rid: &str,
    ) -> Result<Option<ThroughputConfig>, AppError> {
        self.record("get_resource_throughput", vec![resource_rid.to_string()]);
        self.state
            .lock()
            .unwrap()
            .resource_throughput
            .as_ref()
            .map(|o| o.get())
            .unwrap_or(Ok(None))
    }

    async fn get_client_encryption_key(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        client_encryption_key_id: &str,
    ) -> Result<serde_json::Value, AppError> {
        self.record(
            "get_client_encryption_key",
            vec![database.to_string(), client_encryption_key_id.to_string()],
        );
        self.state
            .lock()
            .unwrap()
            .encryption_key
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("get_client_encryption_key")))
    }

    async fn query_documents(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
        query: &str,
        partition_key: Option<Vec<serde_json::Value>>,
    ) -> Result<QueryPageStream, AppError> {
        self.record(
            "query_documents",
            vec![
                database.to_string(),
                container.to_string(),
                query.to_string(),
                partition_key
                    .as_deref()
                    .map(describe_query_partition_key)
                    .unwrap_or_else(|| "cross-partition".to_string()),
            ],
        );

        let mut state = self.state.lock().unwrap();
        match state.query_pages.take() {
            Some(Ok(pages)) => Ok(Box::pin(stream::iter(pages.into_iter().map(Ok)))),
            Some(Err(err)) => Err(err),
            None => Err(unscripted("query_documents")),
        }
    }

    async fn read_document(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<serde_json::Value, AppError> {
        self.record(
            "read_document",
            vec![
                database.to_string(),
                container.to_string(),
                describe_partition_key(&partition_key),
                document_id.to_string(),
            ],
        );
        self.state
            .lock()
            .unwrap()
            .document
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("read_document")))
    }

    async fn upsert_document(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        _document: &serde_json::Value,
    ) -> Result<Option<f64>, AppError> {
        self.record(
            "upsert_document",
            vec![
                database.to_string(),
                container.to_string(),
                describe_partition_key(&partition_key),
                document_id.to_string(),
            ],
        );
        // Taken and dropped before the hook runs: the hook may re-enter the
        // fake, and the lock is not reentrant.
        let hook = self.state.lock().unwrap().upsert_hook.clone();
        if let Some(hook) = hook {
            hook(document_id);
        }

        let state = self.state.lock().unwrap();
        if let Some(scripted) = state.upsert_by_id.get(document_id) {
            return match scripted {
                Ok(charge) => Ok(*charge),
                Err(err) => Err(err.clone()),
            };
        }
        match &state.upsert_result {
            Some(Ok(charge)) => Ok(*charge),
            Some(Err(err)) => Err(err.clone()),
            None => Ok(None),
        }
    }

    async fn replace_document(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
        _document: &serde_json::Value,
    ) -> Result<(), AppError> {
        self.record(
            "replace_document",
            vec![
                database.to_string(),
                container.to_string(),
                describe_partition_key(&partition_key),
                document_id.to_string(),
            ],
        );
        let state = self.state.lock().unwrap();
        match &state.replace_result {
            Some(Ok(())) | None => Ok(()),
            Some(Err(err)) => Err(err.clone()),
        }
    }

    async fn delete_document(
        &self,
        _profile: &ConnectionProfile,
        database: &str,
        container: &str,
        partition_key: Vec<PartitionKeyValue>,
        document_id: &str,
    ) -> Result<(), AppError> {
        self.record(
            "delete_document",
            vec![
                database.to_string(),
                container.to_string(),
                describe_partition_key(&partition_key),
                document_id.to_string(),
            ],
        );
        let state = self.state.lock().unwrap();
        match &state.delete_document_result {
            Some(Ok(())) | None => Ok(()),
            Some(Err(err)) => Err(err.clone()),
        }
    }

    async fn ensure_client_available(&self, profile: &ConnectionProfile) -> Result<(), AppError> {
        self.record("ensure_client_available", vec![profile.id.clone()]);
        let state = self.state.lock().unwrap();
        match &state.ensure_client_result {
            Some(Ok(())) | None => Ok(()),
            Some(Err(err)) => Err(err.clone()),
        }
    }

    async fn fetch_azure_monitor_metrics(
        &self,
        resource_id: &str,
        query_params: &[(&str, String)],
    ) -> Result<serde_json::Value, AppError> {
        let mut args = vec![resource_id.to_string()];
        args.extend(
            query_params
                .iter()
                .map(|(key, value)| format!("{}={}", key, value)),
        );
        self.record("fetch_azure_monitor_metrics", args);
        self.state
            .lock()
            .unwrap()
            .monitor_metrics
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("fetch_azure_monitor_metrics")))
    }

    async fn fetch_azure_monitor_metric_definitions(
        &self,
        resource_id: &str,
    ) -> Result<serde_json::Value, AppError> {
        self.record(
            "fetch_azure_monitor_metric_definitions",
            vec![resource_id.to_string()],
        );
        self.state
            .lock()
            .unwrap()
            .monitor_metric_definitions
            .as_ref()
            .map(|o| o.get())
            .unwrap_or_else(|| Err(unscripted("fetch_azure_monitor_metric_definitions")))
    }
}
