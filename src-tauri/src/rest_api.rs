//! Direct Cosmos DB REST API calls for operations not well-supported by the SDK.
//!
//! The workaround originates from `azure_data_cosmos` 0.30, whose `query_containers`
//! sends POST requests that Cosmos DB interprets as container *creation* requests.
//! This module implements direct GET-based listing via the REST API instead.
//! Whether the SDK bug still reproduces on the currently pinned version has not been
//! re-verified — doing so requires a live account or the Cosmos DB emulator.

use base64::{engine::general_purpose::STANDARD as BASE64, Engine};
use chrono::Utc;
use hmac::{Hmac, KeyInit, Mac};
use once_cell::sync::Lazy;
use sha2::Sha256;

use crate::error::AppError;
use crate::models::{
    ClientEncryptionPolicy, ConnectionProfile, ContainerInfo, CosmosCredential, DatabaseInfo,
    ThroughputConfig,
};

type HmacSha256 = Hmac<Sha256>;

/// Shared HTTP client for connection reuse and better performance.
static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .expect("Failed to create HTTP client")
});

/// Client used only for emulator endpoints, which present a self-signed certificate.
///
/// Kept separate from [`HTTP_CLIENT`] so certificate validation can never be
/// skipped for a production account: [`client_for`] picks this one only when
/// [`crate::emulator::is_emulator_endpoint`] accepts the host.
static EMULATOR_HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(30))
        .danger_accept_invalid_certs(true)
        .build()
        .expect("Failed to create emulator HTTP client")
});

/// Selects the HTTP client appropriate for `endpoint`.
fn client_for(endpoint: &str) -> &'static reqwest::Client {
    if crate::emulator::is_emulator_endpoint(endpoint) {
        &EMULATOR_HTTP_CLIENT
    } else {
        &HTTP_CLIENT
    }
}

/// Generate the Cosmos DB authorization header for a master key.
///
/// See: https://learn.microsoft.com/en-us/rest/api/cosmos-db/access-control-on-cosmosdb-resources
fn generate_auth_token(
    key: &str,
    verb: &str,
    resource_type: &str,
    resource_link: &str,
    date: &str,
) -> Result<String, AppError> {
    let key_bytes = BASE64
        .decode(key)
        .map_err(|e| AppError::Connection(format!("Invalid key encoding: {}", e)))?;

    let payload = format!(
        "{}\n{}\n{}\n{}\n\n",
        verb.to_lowercase(),
        resource_type.to_lowercase(),
        resource_link,
        date.to_lowercase(),
    );

    let mut mac = <HmacSha256 as KeyInit>::new_from_slice(&key_bytes)
        .map_err(|e| AppError::Connection(format!("HMAC error: {}", e)))?;
    mac.update(payload.as_bytes());
    let signature = BASE64.encode(mac.finalize().into_bytes());

    let token = format!("type=master&ver=1.0&sig={}", signature);

    // URL-encode the token
    Ok(urlencoding(&token))
}

/// Generate the Cosmos DB authorization header for a Microsoft Entra ID token.
///
/// Unlike the master-key header there is no signature to compute: the OAuth
/// token *is* the `sig` component. The `aad` token type is what distinguishes
/// it from `master`.
///
/// See: https://learn.microsoft.com/en-us/rest/api/cosmos-db/access-control-on-cosmosdb-resources
async fn generate_aad_auth_token() -> Result<String, AppError> {
    let token = crate::auth::cosmos_credential().access_token().await?;
    Ok(urlencoding(&format!(
        "type=aad&ver=1.0&sig={}",
        token.secret()
    )))
}

fn urlencoding(input: &str) -> String {
    let mut result = String::new();
    for c in input.chars() {
        match c {
            'A'..='Z' | 'a'..='z' | '0'..='9' | '-' | '_' | '.' | '~' => result.push(c),
            _ => {
                for byte in c.to_string().as_bytes() {
                    result.push_str(&format!("%{:02X}", byte));
                }
            }
        }
    }
    result
}

fn cosmos_date() -> String {
    Utc::now().format("%a, %d %b %Y %H:%M:%S GMT").to_string()
}

/// REST API version negotiated with Cosmos DB for every request.
const COSMOS_API_VERSION: &str = "2020-07-15";

/// Builds an authorized request for a Cosmos DB resource.
///
/// `resource_type` and `resource_link` feed the signature and must match the
/// Cosmos DB access-control rules (e.g. type `colls` with link `dbs/<db>` when
/// creating a container). `path` is appended to the account endpoint.
///
/// Callers add any per-operation headers and the body to the returned builder,
/// then hand the response to [`ensure_success`].
async fn authorized_request(
    profile: &ConnectionProfile,
    method: reqwest::Method,
    resource_type: &str,
    resource_link: &str,
    path: &str,
) -> Result<reqwest::RequestBuilder, AppError> {
    let date = cosmos_date();
    let auth = match profile.credential() {
        CosmosCredential::Key(key) => {
            generate_auth_token(key, method.as_str(), resource_type, resource_link, &date)?
        }
        CosmosCredential::EntraId => generate_aad_auth_token().await?,
    };
    let url = format!("{}{}", profile.endpoint.trim_end_matches('/'), path);

    Ok(client_for(&profile.endpoint)
        .request(method, &url)
        .header("Authorization", auth)
        .header("x-ms-date", date)
        .header("x-ms-version", COSMOS_API_VERSION))
}

/// Converts a non-2xx Cosmos DB response into an [`AppError::Cosmos`] carrying
/// the status code and response body, which is where Cosmos puts its diagnostics.
async fn ensure_success(response: reqwest::Response) -> Result<reqwest::Response, AppError> {
    if response.status().is_success() {
        return Ok(response);
    }

    let status = response.status().as_u16();
    let body = response
        .text()
        .await
        .unwrap_or_else(|_| "unknown error".to_string());
    Err(AppError::Cosmos(format!("{}: {}", status, body)))
}

/// Parses a successful response body as JSON.
async fn json_body(response: reqwest::Response) -> Result<serde_json::Value, AppError> {
    response
        .json()
        .await
        .map_err(|e| AppError::Serialization(format!("Failed to parse response: {}", e)))
}

/// Sends a request built by [`authorized_request`], mapping transport failures
/// to [`AppError::Connection`] and HTTP failures to [`AppError::Cosmos`].
async fn send(request: reqwest::RequestBuilder) -> Result<reqwest::Response, AppError> {
    let response = request
        .send()
        .await
        .map_err(|e| AppError::Connection(format!("Request failed: {}", e)))?;
    ensure_success(response).await
}

/// Runs a GET against a Cosmos resource and returns the parsed JSON body.
async fn get_json(
    profile: &ConnectionProfile,
    resource_type: &str,
    resource_link: &str,
    path: &str,
) -> Result<serde_json::Value, AppError> {
    let request = authorized_request(
        profile,
        reqwest::Method::GET,
        resource_type,
        resource_link,
        path,
    )
    .await?;
    json_body(send(request).await?).await
}

/// Runs a DELETE against a Cosmos resource, discarding the response body.
async fn delete_resource(
    profile: &ConnectionProfile,
    resource_type: &str,
    resource_link: &str,
    path: &str,
) -> Result<(), AppError> {
    let request = authorized_request(
        profile,
        reqwest::Method::DELETE,
        resource_type,
        resource_link,
        path,
    )
    .await?;
    send(request).await?;
    Ok(())
}

/// List all databases in a Cosmos DB account using the REST API.
pub async fn list_databases_rest(
    profile: &ConnectionProfile,
) -> Result<Vec<DatabaseInfo>, AppError> {
    let body = get_json(profile, "dbs", "", "/dbs").await?;
    Ok(parse_database_list(&body))
}

fn parse_database_list(body: &serde_json::Value) -> Vec<DatabaseInfo> {
    body["Databases"]
        .as_array()
        .map(|databases| {
            databases
                .iter()
                .filter_map(|db| {
                    db["id"]
                        .as_str()
                        .map(|id| DatabaseInfo { id: id.to_string() })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// List all containers in a database using the REST API.
pub async fn list_containers_rest(
    profile: &ConnectionProfile,
    database: &str,
) -> Result<Vec<ContainerInfo>, AppError> {
    let body = get_json(
        profile,
        "colls",
        &format!("dbs/{}", database),
        &format!("/dbs/{}/colls", database),
    )
    .await?;

    Ok(parse_container_list(&body))
}

fn parse_container_list(body: &serde_json::Value) -> Vec<ContainerInfo> {
    body["DocumentCollections"]
        .as_array()
        .map(|containers| {
            containers
                .iter()
                .filter_map(|c| {
                    let id = c["id"].as_str()?;
                    let paths = c["partitionKey"]["paths"]
                        .as_array()
                        .map(|arr| {
                            arr.iter()
                                .filter_map(|p| p.as_str().map(|s| s.to_string()))
                                .collect()
                        })
                        .unwrap_or_default();
                    Some(ContainerInfo {
                        id: id.to_string(),
                        partition_key_paths: paths,
                        client_encryption_policy: ClientEncryptionPolicy::from_container_json(c),
                    })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Get database settings using the REST API.
pub async fn get_database_rest(
    profile: &ConnectionProfile,
    database: &str,
) -> Result<serde_json::Value, AppError> {
    get_json(
        profile,
        "dbs",
        &format!("dbs/{}", database),
        &format!("/dbs/{}", database),
    )
    .await
}

/// Get container settings using the REST API.
pub async fn get_container_rest(
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
) -> Result<serde_json::Value, AppError> {
    let link = format!("dbs/{}/colls/{}", database, container);
    get_json(profile, "colls", &link, &format!("/{}", link)).await
}

/// Get a client encryption key document using the REST API.
pub async fn get_client_encryption_key_rest(
    profile: &ConnectionProfile,
    database: &str,
    client_encryption_key_id: &str,
) -> Result<serde_json::Value, AppError> {
    let link = format!(
        "dbs/{}/clientencryptionkeys/{}",
        database, client_encryption_key_id
    );
    get_json(
        profile,
        "clientencryptionkeys",
        &link,
        &format!("/{}", link),
    )
    .await
}

/// Delete a database using the REST API.
pub async fn delete_database_rest(
    profile: &ConnectionProfile,
    database: &str,
) -> Result<(), AppError> {
    delete_resource(
        profile,
        "dbs",
        &format!("dbs/{}", database),
        &format!("/dbs/{}", database),
    )
    .await
}

/// Delete a container using the REST API.
pub async fn delete_container_rest(
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
) -> Result<(), AppError> {
    let link = format!("dbs/{}/colls/{}", database, container);
    delete_resource(profile, "colls", &link, &format!("/{}", link)).await
}

/// Create a database using the REST API.
///
/// A `throughput` provisions it on the database itself, which is what makes the
/// throughput shared by every container created inside it.
pub async fn create_database_rest(
    profile: &ConnectionProfile,
    database_id: &str,
    throughput: Option<&ThroughputConfig>,
) -> Result<(), AppError> {
    let mut request = authorized_request(profile, reqwest::Method::POST, "dbs", "", "/dbs")
        .await?
        .header("Content-Type", "application/json");

    if let Some((header, value)) = throughput.map(throughput_header) {
        request = request.header(header, value);
    }

    send(request.json(&serde_json::json!({ "id": database_id }))).await?;
    Ok(())
}

/// How one query request should be scoped and paged.
#[derive(Debug, Default, Clone)]
pub struct QueryExecution<'a> {
    /// The logical partition to query, as the components of its key.
    pub partition_key: Option<&'a [serde_json::Value]>,
    /// Lets the gateway fan the query out across physical partitions.
    pub cross_partition: bool,
    /// One physical partition to target, from `pkranges`.
    ///
    /// This is how an aggregate the gateway refuses to run across partitions is
    /// run per partition instead, with the results merged on the client.
    pub partition_key_range_id: Option<&'a str>,
    pub max_items: Option<usize>,
    pub continuation: Option<&'a str>,
}

/// One page of query results straight off the REST API.
#[derive(Debug, Default, Clone)]
pub struct RawQueryPage {
    pub items: Vec<serde_json::Value>,
    pub request_charge: Option<f64>,
    pub activity_id: Option<String>,
    pub query_metrics: Option<String>,
    pub continuation: Option<String>,
}

fn header_string(response: &reqwest::Response, name: &str) -> Option<String> {
    response
        .headers()
        .get(name)
        .and_then(|value| value.to_str().ok())
        .map(|value| value.to_string())
        .filter(|value| !value.trim().is_empty())
}

/// Runs a query through the REST API.
///
/// The SDK is not used for queries: its cross-partition pipeline advertises no
/// query-rewrite features (`SUPPORTED_QUERY_FEATURES = "None"`), so the gateway
/// rejects any cross-partition aggregate, GROUP BY, DISTINCT or ORDER BY with a
/// bare `400`. Going through REST puts the choice of gateway fan-out versus
/// client-side merging in our hands.
pub async fn query_documents_rest(
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
    query: &str,
    execution: &QueryExecution<'_>,
) -> Result<RawQueryPage, AppError> {
    let link = format!("dbs/{}/colls/{}", database, container);
    let mut request = authorized_request(
        profile,
        reqwest::Method::POST,
        "docs",
        &link,
        &format!("/{}/docs", link),
    )
    .await?
    // Cosmos DB distinguishes a query from a document insert by content type
    // alone; the wrong one here is silently treated as a create.
    .header("Content-Type", "application/query+json")
    .header("x-ms-documentdb-isquery", "true");

    if let Some(components) = execution.partition_key {
        request = request.header(
            "x-ms-documentdb-partitionkey",
            serde_json::Value::Array(components.to_vec()).to_string(),
        );
    }
    if execution.cross_partition {
        request = request.header("x-ms-documentdb-query-enablecrosspartition", "true");
    }
    if let Some(range_id) = execution.partition_key_range_id {
        request = request.header("x-ms-documentdb-partitionkeyrangeid", range_id);
    }
    if let Some(max_items) = execution.max_items {
        request = request.header("x-ms-max-item-count", max_items.to_string());
    }
    if let Some(continuation) = execution.continuation {
        request = request.header("x-ms-continuation", continuation);
    }

    let response = send(
        request
            .header("x-ms-documentdb-populatequerymetrics", "true")
            .json(&serde_json::json!({ "query": query, "parameters": [] })),
    )
    .await?;

    let request_charge =
        header_string(&response, "x-ms-request-charge").and_then(|value| value.parse::<f64>().ok());
    let activity_id = header_string(&response, "x-ms-activity-id");
    let query_metrics = header_string(&response, "x-ms-documentdb-query-metrics");
    let continuation = header_string(&response, "x-ms-continuation");

    let body = json_body(response).await?;
    let items = body["Documents"].as_array().cloned().unwrap_or_default();

    Ok(RawQueryPage {
        items,
        request_charge,
        activity_id,
        query_metrics,
        continuation,
    })
}

/// Lists the ids of a container's physical partitions.
///
/// Needed to fan a query out by hand: each id is passed back as
/// [`QueryExecution::partition_key_range_id`].
pub async fn list_partition_key_range_ids_rest(
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
) -> Result<Vec<String>, AppError> {
    let link = format!("dbs/{}/colls/{}", database, container);
    let body = get_json(profile, "pkranges", &link, &format!("/{}/pkranges", link)).await?;

    Ok(body["PartitionKeyRanges"]
        .as_array()
        .map(|ranges| {
            ranges
                .iter()
                .filter_map(|range| range["id"].as_str().map(|id| id.to_string()))
                .collect()
        })
        .unwrap_or_default())
}

/// Everything that defines a container at creation time.
///
/// Grouped into one struct because `recreate_container` and `duplicate_container`
/// both read this shape off an existing container and replay it verbatim; keeping
/// it together makes it obvious when a newly supported setting is not carried over.
#[derive(Debug, Default, Clone)]
pub struct ContainerDefinition<'a> {
    pub container_id: &'a str,
    pub partition_key_paths: &'a [String],
    pub throughput: Option<&'a ThroughputConfig>,
    pub default_ttl: Option<i32>,
    pub indexing_policy: Option<&'a serde_json::Value>,
    pub unique_key_policy: Option<&'a serde_json::Value>,
}

impl<'a> ContainerDefinition<'a> {
    /// A container with only the two settings Cosmos DB requires.
    pub fn new(container_id: &'a str, partition_key_paths: &'a [String]) -> Self {
        Self {
            container_id,
            partition_key_paths,
            ..Self::default()
        }
    }
}

/// Create a container using the REST API.
pub async fn create_container_rest(
    profile: &ConnectionProfile,
    database: &str,
    definition: &ContainerDefinition<'_>,
) -> Result<(), AppError> {
    let ContainerDefinition {
        container_id,
        partition_key_paths,
        throughput,
        default_ttl,
        indexing_policy,
        unique_key_policy,
    } = *definition;

    let body = build_create_container_body(
        container_id,
        partition_key_paths,
        default_ttl,
        indexing_policy,
        unique_key_policy,
    );

    let mut request = authorized_request(
        profile,
        reqwest::Method::POST,
        "colls",
        &format!("dbs/{}", database),
        &format!("/dbs/{}/colls", database),
    )
    .await?
    .header("Content-Type", "application/json");

    if let Some((header, value)) = throughput.map(throughput_header) {
        request = request.header(header, value);
    }

    send(request.json(&body)).await?;
    Ok(())
}

/// Maps a throughput configuration to the Cosmos DB provisioning header it requires.
fn throughput_header(throughput: &ThroughputConfig) -> (&'static str, String) {
    match throughput {
        ThroughputConfig::Manual { rus } => ("x-ms-offer-throughput", rus.to_string()),
        ThroughputConfig::Autoscale { max_rus } => (
            "x-ms-cosmos-offer-autopilot-settings",
            format!("{{\"maxThroughput\":{}}}", max_rus),
        ),
    }
}

/// The container fields a replace may override.
///
/// A Cosmos DB container replace is a whole-document PUT, so anything left out of
/// the body is dropped. Everything not named here is copied off the existing
/// container instead, which is what keeps an indexing-policy edit from silently
/// clearing the TTL (and vice versa).
#[derive(Debug, Default, Clone)]
pub struct ContainerReplaceOverrides<'a> {
    pub indexing_policy: Option<&'a serde_json::Value>,
    /// `Some(None)` clears the TTL; `None` carries the existing one over.
    pub default_ttl: Option<Option<i32>>,
    /// The Cosmos DB spelling — "Geography" or "Geometry".
    pub geospatial_type: Option<&'a str>,
}

fn build_replace_container_body(
    existing_container: &serde_json::Value,
    overrides: &ContainerReplaceOverrides<'_>,
) -> Result<serde_json::Value, AppError> {
    let Some(id) = existing_container.get("id").cloned() else {
        return Err(AppError::InvalidInput(
            "Container payload missing 'id'".to_string(),
        ));
    };
    let Some(partition_key) = existing_container.get("partitionKey").cloned() else {
        return Err(AppError::InvalidInput(
            "Container payload missing 'partitionKey'".to_string(),
        ));
    };

    let mut body = serde_json::Map::new();
    body.insert("id".to_string(), id);
    body.insert("partitionKey".to_string(), partition_key);

    for field in [
        "indexingPolicy",
        "defaultTtl",
        "geospatialConfig",
        "uniqueKeyPolicy",
        "conflictResolutionPolicy",
        "analyticalStorageTtl",
        "computedProperties",
        "vectorEmbeddingPolicy",
        "fullTextPolicy",
    ] {
        if let Some(value) = existing_container.get(field) {
            if !value.is_null() {
                body.insert(field.to_string(), value.clone());
            }
        }
    }

    if let Some(policy) = overrides.indexing_policy {
        body.insert("indexingPolicy".to_string(), policy.clone());
    }
    if let Some(ttl) = overrides.default_ttl {
        match ttl {
            Some(seconds) => {
                body.insert(
                    "defaultTtl".to_string(),
                    serde_json::Value::Number(seconds.into()),
                );
            }
            // Cosmos DB turns TTL off by the field being absent, not by a null.
            None => {
                body.remove("defaultTtl");
            }
        }
    }
    if let Some(geospatial_type) = overrides.geospatial_type {
        body.insert(
            "geospatialConfig".to_string(),
            serde_json::json!({ "type": geospatial_type }),
        );
    }

    Ok(serde_json::Value::Object(body))
}

/// Replace a container indexing policy while preserving other container settings.
pub async fn replace_container_indexing_policy_rest(
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
    existing_container: &serde_json::Value,
    indexing_policy: &serde_json::Value,
) -> Result<serde_json::Value, AppError> {
    replace_container_rest(
        profile,
        database,
        container,
        existing_container,
        &ContainerReplaceOverrides {
            indexing_policy: Some(indexing_policy),
            ..ContainerReplaceOverrides::default()
        },
    )
    .await
}

/// Replace a container, overriding the named settings and preserving the rest.
pub async fn replace_container_rest(
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
    existing_container: &serde_json::Value,
    overrides: &ContainerReplaceOverrides<'_>,
) -> Result<serde_json::Value, AppError> {
    let link = format!("dbs/{}/colls/{}", database, container);
    let body = build_replace_container_body(existing_container, overrides)?;

    let mut request = authorized_request(
        profile,
        reqwest::Method::PUT,
        "colls",
        &link,
        &format!("/{}", link),
    )
    .await?
    .header("Content-Type", "application/json");

    // Send the ETag so a concurrent policy change is rejected rather than clobbered.
    if let Some(etag) = existing_container.get("_etag").and_then(|v| v.as_str()) {
        if !etag.trim().is_empty() {
            request = request.header("If-Match", etag);
        }
    }

    json_body(send(request.json(&body)).await?).await
}

fn build_create_container_body(
    container_id: &str,
    partition_key_paths: &[String],
    default_ttl: Option<i32>,
    indexing_policy: Option<&serde_json::Value>,
    unique_key_policy: Option<&serde_json::Value>,
) -> serde_json::Value {
    let kind = if partition_key_paths.len() > 1 {
        "MultiHash"
    } else {
        "Hash"
    };

    let mut body = serde_json::Map::new();
    body.insert(
        "id".to_string(),
        serde_json::Value::String(container_id.to_string()),
    );
    body.insert(
        "partitionKey".to_string(),
        serde_json::json!({
            "paths": partition_key_paths,
            "kind": kind,
            "version": 2
        }),
    );
    if let Some(ttl) = default_ttl {
        body.insert(
            "defaultTtl".to_string(),
            serde_json::Value::Number(ttl.into()),
        );
    }
    if let Some(policy) = indexing_policy {
        body.insert("indexingPolicy".to_string(), policy.clone());
    }
    if let Some(policy) = unique_key_policy {
        body.insert("uniqueKeyPolicy".to_string(), policy.clone());
    }
    serde_json::Value::Object(body)
}

/// Get throughput configuration for a container by resource RID.
pub async fn get_container_throughput_rest(
    profile: &ConnectionProfile,
    container_rid: &str,
) -> Result<Option<ThroughputConfig>, AppError> {
    get_resource_throughput_rest(profile, container_rid).await
}

/// Get throughput configuration for any Cosmos resource by resource RID.
pub async fn get_resource_throughput_rest(
    profile: &ConnectionProfile,
    resource_rid: &str,
) -> Result<Option<ThroughputConfig>, AppError> {
    if resource_rid.trim().is_empty() {
        return Ok(None);
    }

    let body = serde_json::json!({
        "query": "SELECT * FROM c WHERE c.offerResourceId = @rid",
        "parameters": [
            { "name": "@rid", "value": resource_rid }
        ]
    });

    let request = authorized_request(profile, reqwest::Method::POST, "offers", "", "/offers")
        .await?
        .header("x-ms-documentdb-isquery", "True")
        .header("x-ms-documentdb-query-enablecrosspartition", "True")
        .header("Content-Type", "application/query+json")
        .json(&body);

    let response = request
        .send()
        .await
        .map_err(|e| AppError::Connection(format!("Request failed: {}", e)))?;

    // Unlike other endpoints, a failure here is not fatal: serverless and some
    // account types simply do not expose an offer for the resource.
    if !response.status().is_success() {
        return Ok(None);
    }

    let body = json_body(response).await?;

    let Some(offer) = body["Offers"].as_array().and_then(|a| a.first()) else {
        return Ok(None);
    };

    Ok(parse_offer_throughput(offer))
}

fn parse_offer_throughput(offer: &serde_json::Value) -> Option<ThroughputConfig> {
    if let Some(max_throughput) = offer["content"]["offerAutopilotSettings"]["maxThroughput"]
        .as_i64()
        .or_else(|| offer["content"]["autopilotSettings"]["maxThroughput"].as_i64())
    {
        return Some(ThroughputConfig::Autoscale {
            max_rus: max_throughput as i32,
        });
    }

    if let Some(throughput) = offer["content"]["offerThroughput"]
        .as_i64()
        .or_else(|| offer["offerThroughput"].as_i64())
    {
        return Some(ThroughputConfig::Manual {
            rus: throughput as i32,
        });
    }

    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AuthMode;

    #[test]
    fn test_container_definition_new_defaults_optional_settings() {
        let paths = vec!["/pk".to_string()];
        let definition = ContainerDefinition::new("items", &paths);

        assert_eq!(definition.container_id, "items");
        assert_eq!(definition.partition_key_paths, paths.as_slice());
        assert!(definition.throughput.is_none());
        assert!(definition.default_ttl.is_none());
        assert!(definition.indexing_policy.is_none());
        assert!(definition.unique_key_policy.is_none());
    }

    #[test]
    fn test_container_definition_struct_update_preserves_required_fields() {
        let paths = vec!["/pk".to_string()];
        let throughput = ThroughputConfig::Manual { rus: 400 };
        let definition = ContainerDefinition {
            throughput: Some(&throughput),
            default_ttl: Some(60),
            ..ContainerDefinition::new("items", &paths)
        };

        assert_eq!(definition.container_id, "items");
        assert_eq!(definition.partition_key_paths, paths.as_slice());
        assert_eq!(definition.default_ttl, Some(60));
        assert!(matches!(
            definition.throughput,
            Some(ThroughputConfig::Manual { rus: 400 })
        ));
    }

    #[test]
    fn test_parse_database_list_reads_ids() {
        let body = serde_json::json!({
            "Databases": [{ "id": "orders" }, { "id": "billing" }]
        });
        let databases = parse_database_list(&body);
        assert_eq!(databases.len(), 2);
        assert_eq!(databases[0].id, "orders");
        assert_eq!(databases[1].id, "billing");
    }

    #[test]
    fn test_parse_database_list_tolerates_missing_and_malformed_entries() {
        assert!(parse_database_list(&serde_json::json!({})).is_empty());
        assert!(parse_database_list(&serde_json::json!({ "Databases": "nope" })).is_empty());
        // Entries without a string id are skipped, not fatal.
        let mixed = serde_json::json!({ "Databases": [{ "id": 1 }, { "id": "ok" }] });
        let databases = parse_database_list(&mixed);
        assert_eq!(databases.len(), 1);
        assert_eq!(databases[0].id, "ok");
    }

    #[test]
    fn test_parse_container_list_reads_ids_and_partition_keys() {
        let body = serde_json::json!({
            "DocumentCollections": [{
                "id": "items",
                "partitionKey": { "paths": ["/tenantId", "/userId"] }
            }, {
                "id": "no-pk"
            }]
        });

        let containers = parse_container_list(&body);
        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].id, "items");
        assert_eq!(
            containers[0].partition_key_paths,
            vec!["/tenantId".to_string(), "/userId".to_string()]
        );
        assert!(containers[0].client_encryption_policy.is_none());
        assert!(containers[1].partition_key_paths.is_empty());
    }

    #[test]
    fn test_parse_container_list_carries_client_encryption_policy() {
        let body = serde_json::json!({
            "DocumentCollections": [{
                "id": "secure",
                "partitionKey": { "paths": ["/id"] },
                "clientEncryptionPolicy": {
                    "policyFormatVersion": 2,
                    "includedPaths": [{
                        "path": "/ssn",
                        "clientEncryptionKeyId": "cek-1",
                        "encryptionType": "Deterministic",
                        "encryptionAlgorithm": "AEAD_AES_256_CBC_HMAC_SHA256"
                    }]
                }
            }]
        });

        let containers = parse_container_list(&body);
        let policy = containers[0]
            .client_encryption_policy
            .as_ref()
            .expect("policy parsed");
        assert_eq!(policy.included_paths.len(), 1);
        assert_eq!(policy.included_paths[0].path, "/ssn");
    }

    #[test]
    fn test_parse_container_list_tolerates_missing_section() {
        assert!(parse_container_list(&serde_json::json!({})).is_empty());
        assert!(parse_container_list(&serde_json::json!({ "DocumentCollections": {} })).is_empty());
    }

    #[test]
    fn test_throughput_header_manual_and_autoscale() {
        assert_eq!(
            throughput_header(&ThroughputConfig::Manual { rus: 400 }),
            ("x-ms-offer-throughput", "400".to_string())
        );
        assert_eq!(
            throughput_header(&ThroughputConfig::Autoscale { max_rus: 4000 }),
            (
                "x-ms-cosmos-offer-autopilot-settings",
                "{\"maxThroughput\":4000}".to_string()
            )
        );
    }

    /// A key-auth profile for tests that never reach the network.
    fn key_profile(endpoint: &str, key: &str) -> ConnectionProfile {
        ConnectionProfile {
            id: "test".to_string(),
            name: "test".to_string(),
            endpoint: endpoint.to_string(),
            key: key.to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    /// A request captured by [`spawn_capture_server`].
    struct CapturedRequest {
        method: String,
        path: String,
        headers: Vec<(String, String)>,
        body: String,
    }

    impl CapturedRequest {
        fn header(&self, name: &str) -> Option<&str> {
            self.headers
                .iter()
                .find(|(key, _)| key.eq_ignore_ascii_case(name))
                .map(|(_, value)| value.as_str())
        }

        fn json(&self) -> serde_json::Value {
            serde_json::from_str(&self.body).expect("request body should be JSON")
        }
    }

    /// Serves exactly one HTTP request from localhost and hands it back.
    ///
    /// The REST helpers are only interesting for the headers and body they put on
    /// the wire, and asserting that needs a real socket — a fake at the
    /// `CosmosApi` seam sits above the layer under test. A hand-rolled server
    /// keeps that check dependency-free.
    async fn spawn_capture_server(
        response_body: &'static str,
    ) -> (String, tokio::task::JoinHandle<CapturedRequest>) {
        spawn_capture_server_with_headers(response_body, &[]).await
    }

    /// As [`spawn_capture_server`], with response headers the caller chooses.
    async fn spawn_capture_server_with_headers(
        response_body: &'static str,
        response_headers: &[(&str, &str)],
    ) -> (String, tokio::task::JoinHandle<CapturedRequest>) {
        let rendered_headers: String = response_headers
            .iter()
            .map(|(name, value)| format!("{}: {}\r\n", name, value))
            .collect();

        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let listener = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("bind loopback");
        let endpoint = format!("http://{}", listener.local_addr().expect("local addr"));

        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.expect("accept");

            let mut raw = Vec::new();
            let mut buffer = [0u8; 1024];
            let (head_end, content_length) = loop {
                let read = socket.read(&mut buffer).await.expect("read request");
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
                // A zero-length read means the peer hung up before finishing.
                assert!(read > 0, "connection closed before the request completed");
            };

            while raw.len() < head_end + content_length {
                let read = socket.read(&mut buffer).await.expect("read body");
                assert!(read > 0, "connection closed mid-body");
                raw.extend_from_slice(&buffer[..read]);
            }

            let text = String::from_utf8_lossy(&raw).to_string();
            let mut lines = text[..head_end].lines();
            let mut request_line = lines.next().unwrap_or_default().split_whitespace();
            let method = request_line.next().unwrap_or_default().to_string();
            let path = request_line.next().unwrap_or_default().to_string();
            let headers = lines
                .filter_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    Some((name.trim().to_string(), value.trim().to_string()))
                })
                .collect();

            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n{}Content-Length: {}\r\n\r\n{}",
                rendered_headers,
                response_body.len(),
                response_body
            );
            socket
                .write_all(response.as_bytes())
                .await
                .expect("write response");
            socket.flush().await.expect("flush response");

            CapturedRequest {
                method,
                path,
                headers,
                body: text[head_end..].to_string(),
            }
        });

        (endpoint, handle)
    }

    /// A key that is valid base64, which is all the signing code requires.
    const TEST_KEY: &str = "dGVzdC1rZXktdGhhdC1pcy1iYXNlNjQtZW5jb2RlZA==";

    #[tokio::test]
    async fn query_documents_rest_marks_the_request_as_a_query() {
        let (endpoint, server) =
            spawn_capture_server(r#"{"Documents":[{"id":"a"},{"id":"b"}],"_count":2}"#).await;
        let profile = key_profile(&endpoint, TEST_KEY);

        let page = query_documents_rest(
            &profile,
            "orders",
            "items",
            "SELECT * FROM c",
            &QueryExecution {
                cross_partition: true,
                max_items: Some(25),
                ..QueryExecution::default()
            },
        )
        .await
        .expect("query should succeed");

        let request = server.await.expect("server task");
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/dbs/orders/colls/items/docs");
        // Content type is what distinguishes a query from a document insert; the
        // wrong one here silently creates a document.
        assert_eq!(
            request.header("Content-Type"),
            Some("application/query+json")
        );
        assert_eq!(request.header("x-ms-documentdb-isquery"), Some("true"));
        assert_eq!(
            request.header("x-ms-documentdb-query-enablecrosspartition"),
            Some("true")
        );
        assert_eq!(request.header("x-ms-max-item-count"), Some("25"));
        assert_eq!(request.json()["query"].as_str(), Some("SELECT * FROM c"));
        assert_eq!(page.items.len(), 2);
    }

    #[tokio::test]
    async fn query_documents_rest_scopes_to_a_partition_key() {
        let (endpoint, server) = spawn_capture_server(r#"{"Documents":[]}"#).await;
        let profile = key_profile(&endpoint, TEST_KEY);
        let components = vec![serde_json::json!("tenant-a"), serde_json::json!(7)];

        query_documents_rest(
            &profile,
            "orders",
            "items",
            "SELECT * FROM c",
            &QueryExecution {
                partition_key: Some(&components),
                ..QueryExecution::default()
            },
        )
        .await
        .expect("query should succeed");

        let request = server.await.expect("server task");
        // Hierarchical keys are sent as every component, in order.
        assert_eq!(
            request.header("x-ms-documentdb-partitionkey"),
            Some(r#"["tenant-a",7]"#)
        );
        assert!(request
            .header("x-ms-documentdb-query-enablecrosspartition")
            .is_none());
    }

    #[tokio::test]
    async fn query_documents_rest_targets_one_physical_partition_and_resumes() {
        let (endpoint, server) = spawn_capture_server(r#"{"Documents":[]}"#).await;
        let profile = key_profile(&endpoint, TEST_KEY);

        query_documents_rest(
            &profile,
            "orders",
            "items",
            "SELECT VALUE COUNT(1) FROM c",
            &QueryExecution {
                partition_key_range_id: Some("3"),
                continuation: Some("token-1"),
                ..QueryExecution::default()
            },
        )
        .await
        .expect("query should succeed");

        let request = server.await.expect("server task");
        assert_eq!(
            request.header("x-ms-documentdb-partitionkeyrangeid"),
            Some("3")
        );
        assert_eq!(request.header("x-ms-continuation"), Some("token-1"));
    }

    #[tokio::test]
    async fn query_documents_rest_reads_the_charge_and_continuation_headers() {
        let (endpoint, server) = spawn_capture_server_with_headers(
            r#"{"Documents":[{"id":"a"}]}"#,
            &[
                ("x-ms-request-charge", "4.25"),
                ("x-ms-continuation", "next-page"),
                ("x-ms-activity-id", "activity-1"),
                ("x-ms-documentdb-query-metrics", "totalExecutionTimeInMs=2"),
            ],
        )
        .await;
        let profile = key_profile(&endpoint, TEST_KEY);

        let page = query_documents_rest(
            &profile,
            "orders",
            "items",
            "SELECT * FROM c",
            &QueryExecution::default(),
        )
        .await
        .expect("query should succeed");

        server.await.expect("server task");
        assert_eq!(page.request_charge, Some(4.25));
        assert_eq!(page.continuation.as_deref(), Some("next-page"));
        assert_eq!(page.activity_id.as_deref(), Some("activity-1"));
        assert_eq!(
            page.query_metrics.as_deref(),
            Some("totalExecutionTimeInMs=2")
        );
    }

    #[tokio::test]
    async fn query_documents_rest_tolerates_a_response_without_documents() {
        let (endpoint, server) = spawn_capture_server(r#"{"_count":0}"#).await;
        let profile = key_profile(&endpoint, TEST_KEY);

        let page = query_documents_rest(
            &profile,
            "orders",
            "items",
            "SELECT * FROM c",
            &QueryExecution::default(),
        )
        .await
        .expect("query should succeed");

        server.await.expect("server task");
        assert!(page.items.is_empty());
        assert!(page.request_charge.is_none());
        assert!(page.continuation.is_none());
    }

    #[tokio::test]
    async fn list_partition_key_range_ids_rest_reads_the_ids() {
        let (endpoint, server) = spawn_capture_server(
            r#"{"PartitionKeyRanges":[{"id":"0"},{"id":"1"},{"minInclusive":""}]}"#,
        )
        .await;
        let profile = key_profile(&endpoint, TEST_KEY);

        let ids = list_partition_key_range_ids_rest(&profile, "orders", "items")
            .await
            .expect("pkranges should be read");

        let request = server.await.expect("server task");
        assert_eq!(request.method, "GET");
        assert_eq!(request.path, "/dbs/orders/colls/items/pkranges");
        // A malformed entry is skipped rather than aborting the fan-out.
        assert_eq!(ids, vec!["0".to_string(), "1".to_string()]);
    }

    #[tokio::test]
    async fn create_database_rest_sends_the_shared_autoscale_header() {
        let (endpoint, server) = spawn_capture_server("{}").await;
        let profile = key_profile(&endpoint, TEST_KEY);

        create_database_rest(
            &profile,
            "orders",
            Some(&ThroughputConfig::Autoscale { max_rus: 4000 }),
        )
        .await
        .expect("create should succeed");

        let request = server.await.expect("server task");
        assert_eq!(request.method, "POST");
        assert_eq!(request.path, "/dbs");
        assert_eq!(request.json()["id"].as_str(), Some("orders"));
        assert_eq!(
            request.header("x-ms-cosmos-offer-autopilot-settings"),
            Some("{\"maxThroughput\":4000}")
        );
    }

    #[tokio::test]
    async fn create_database_rest_sends_the_manual_throughput_header() {
        let (endpoint, server) = spawn_capture_server("{}").await;
        let profile = key_profile(&endpoint, TEST_KEY);

        create_database_rest(
            &profile,
            "orders",
            Some(&ThroughputConfig::Manual { rus: 800 }),
        )
        .await
        .expect("create should succeed");

        let request = server.await.expect("server task");
        assert_eq!(request.header("x-ms-offer-throughput"), Some("800"));
    }

    #[tokio::test]
    async fn create_database_rest_sends_no_throughput_header_without_one() {
        let (endpoint, server) = spawn_capture_server("{}").await;
        let profile = key_profile(&endpoint, TEST_KEY);

        create_database_rest(&profile, "orders", None)
            .await
            .expect("create should succeed");

        let request = server.await.expect("server task");
        assert!(request.header("x-ms-offer-throughput").is_none());
        assert!(request
            .header("x-ms-cosmos-offer-autopilot-settings")
            .is_none());
    }

    #[tokio::test]
    async fn create_container_rest_sends_the_throughput_header() {
        let (endpoint, server) = spawn_capture_server("{}").await;
        let profile = key_profile(&endpoint, TEST_KEY);
        let paths = vec!["/pk".to_string()];
        let throughput = ThroughputConfig::Manual { rus: 400 };

        create_container_rest(
            &profile,
            "orders",
            &ContainerDefinition {
                throughput: Some(&throughput),
                ..ContainerDefinition::new("items", &paths)
            },
        )
        .await
        .expect("create should succeed");

        let request = server.await.expect("server task");
        assert_eq!(request.path, "/dbs/orders/colls");
        assert_eq!(request.header("x-ms-offer-throughput"), Some("400"));
    }

    #[tokio::test]
    async fn replace_container_rest_puts_the_new_settings_with_the_etag() {
        let (endpoint, server) = spawn_capture_server("{}").await;
        let profile = key_profile(&endpoint, TEST_KEY);
        let existing = serde_json::json!({
            "id": "items",
            "partitionKey": { "paths": ["/pk"], "kind": "Hash" },
            "defaultTtl": 60,
            "_etag": "\"0x8D9\""
        });

        replace_container_rest(
            &profile,
            "orders",
            "items",
            &existing,
            &ContainerReplaceOverrides {
                default_ttl: Some(Some(-1)),
                geospatial_type: Some("Geometry"),
                ..ContainerReplaceOverrides::default()
            },
        )
        .await
        .expect("replace should succeed");

        let request = server.await.expect("server task");
        assert_eq!(request.method, "PUT");
        assert_eq!(request.path, "/dbs/orders/colls/items");
        assert_eq!(request.header("If-Match"), Some("\"0x8D9\""));
        let body = request.json();
        assert_eq!(body["defaultTtl"].as_i64(), Some(-1));
        assert_eq!(body["geospatialConfig"]["type"].as_str(), Some("Geometry"));
    }

    #[tokio::test]
    async fn replace_container_rest_omits_if_match_without_an_etag() {
        let (endpoint, server) = spawn_capture_server("{}").await;
        let profile = key_profile(&endpoint, TEST_KEY);
        let existing = serde_json::json!({
            "id": "items",
            "partitionKey": { "paths": ["/pk"], "kind": "Hash" },
            "_etag": "  "
        });

        replace_container_rest(
            &profile,
            "orders",
            "items",
            &existing,
            &ContainerReplaceOverrides::default(),
        )
        .await
        .expect("replace should succeed");

        assert!(server
            .await
            .expect("server task")
            .header("If-Match")
            .is_none());
    }

    #[tokio::test]
    async fn replace_container_rest_omits_if_match_when_the_read_had_no_etag() {
        let (endpoint, server) = spawn_capture_server("{}").await;
        let profile = key_profile(&endpoint, TEST_KEY);
        let existing = serde_json::json!({
            "id": "items",
            "partitionKey": { "paths": ["/pk"], "kind": "Hash" }
        });

        replace_container_rest(
            &profile,
            "orders",
            "items",
            &existing,
            &ContainerReplaceOverrides::default(),
        )
        .await
        .expect("replace should succeed");

        assert!(server
            .await
            .expect("server task")
            .header("If-Match")
            .is_none());
    }

    #[tokio::test]
    async fn test_authorized_request_builds_signed_url() {
        let profile = key_profile(
            "https://acct.documents.azure.com:443/",
            "dGVzdC1rZXktZm9yLWNvc21vcy1kYg==",
        );
        let request = authorized_request(
            &profile,
            reqwest::Method::GET,
            "colls",
            "dbs/mydb",
            "/dbs/mydb/colls",
        )
        .await
        .expect("build request")
        .build()
        .expect("finalize request");

        assert_eq!(request.method(), reqwest::Method::GET);
        assert_eq!(
            request.url().as_str(),
            "https://acct.documents.azure.com/dbs/mydb/colls"
        );
        assert!(request
            .headers()
            .get("authorization")
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("type%3Dmaster"));
        assert!(request.headers().contains_key("x-ms-date"));
        assert_eq!(
            request.headers().get("x-ms-version").unwrap(),
            COSMOS_API_VERSION
        );
    }

    #[tokio::test]
    async fn test_authorized_request_rejects_invalid_key() {
        let profile = key_profile("https://acct.documents.azure.com", "not-base64!!!");
        let err = authorized_request(&profile, reqwest::Method::GET, "dbs", "", "/dbs")
            .await
            .expect_err("invalid key must fail before any network call");
        assert!(matches!(err, AppError::Connection(_)));
    }

    #[test]
    fn test_aad_auth_header_carries_the_raw_token_as_signature() {
        // The Entra ID header wraps the OAuth token verbatim as `sig`, in
        // contrast to the master-key header whose `sig` is an HMAC.
        let header = urlencoding("type=aad&ver=1.0&sig=header.payload.signature");

        assert_eq!(
            header,
            "type%3Daad%26ver%3D1.0%26sig%3Dheader.payload.signature"
        );
    }

    #[test]
    fn test_entra_id_profile_never_signs_with_a_stale_key() {
        // A profile switched to Entra ID may still carry an old key; it must
        // never be used to build a master-key signature.
        let mut profile = key_profile("https://acct.documents.azure.com", "c3RhbGUta2V5");
        profile.auth_mode = AuthMode::EntraId;

        assert_eq!(profile.credential(), CosmosCredential::EntraId);
    }

    #[test]
    fn test_urlencoding_alphanumeric() {
        assert_eq!(urlencoding("abc123"), "abc123");
        assert_eq!(urlencoding("ABC"), "ABC");
        assert_eq!(urlencoding("test"), "test");
    }

    #[test]
    fn test_urlencoding_safe_chars() {
        assert_eq!(urlencoding("-_.~"), "-_.~");
        assert_eq!(urlencoding("a-b_c.d~e"), "a-b_c.d~e");
    }

    #[test]
    fn test_urlencoding_special_chars() {
        assert_eq!(urlencoding("="), "%3D");
        assert_eq!(urlencoding("&"), "%26");
        assert_eq!(urlencoding(" "), "%20");
        assert_eq!(urlencoding("/"), "%2F");
    }

    #[test]
    fn test_urlencoding_mixed() {
        assert_eq!(urlencoding("type=master"), "type%3Dmaster");
        assert_eq!(urlencoding("a=b&c=d"), "a%3Db%26c%3Dd");
    }

    #[test]
    fn test_urlencoding_empty() {
        assert_eq!(urlencoding(""), "");
    }

    #[test]
    fn test_urlencoding_unicode() {
        // Unicode characters should be percent-encoded byte by byte
        let result = urlencoding("日本");
        assert!(result.starts_with("%"));
        assert!(!result.contains("日"));
    }

    #[test]
    fn test_cosmos_date_format() {
        let date = cosmos_date();
        // Format: "Sat, 01 Jan 2000 00:00:00 GMT"
        assert!(date.contains("GMT"));
        assert!(date.contains(","));
        // Should have day, month, year
        let parts: Vec<&str> = date.split(' ').collect();
        assert!(parts.len() >= 5);
    }

    #[test]
    fn test_generate_auth_token_valid_key() {
        // Valid base64 key
        let key = "dGVzdC1rZXktZm9yLWNvc21vcy1kYg=="; // "test-key-for-cosmos-db" base64 encoded
        let date = "Sat, 07 Feb 2026 14:00:00 GMT";

        let result = generate_auth_token(key, "GET", "dbs", "", date);
        assert!(result.is_ok());

        let token = result.unwrap();
        assert!(token.starts_with("type%3Dmaster%26ver%3D1.0%26sig%3D"));
    }

    #[test]
    fn test_generate_auth_token_invalid_key() {
        // Invalid base64
        let key = "not-valid-base64!!!";
        let date = "Sat, 07 Feb 2026 14:00:00 GMT";

        let result = generate_auth_token(key, "GET", "dbs", "", date);
        assert!(result.is_err());

        let err = result.unwrap_err();
        assert!(matches!(err, AppError::Connection(_)));
    }

    #[test]
    fn test_generate_auth_token_different_verbs() {
        let key = "dGVzdC1rZXktZm9yLWNvc21vcy1kYg==";
        let date = "Sat, 07 Feb 2026 14:00:00 GMT";

        let get_token = generate_auth_token(key, "GET", "dbs", "", date).unwrap();
        let post_token = generate_auth_token(key, "POST", "dbs", "", date).unwrap();
        let delete_token = generate_auth_token(key, "DELETE", "dbs", "", date).unwrap();

        // Different verbs should produce different tokens
        assert_ne!(get_token, post_token);
        assert_ne!(get_token, delete_token);
        assert_ne!(post_token, delete_token);
    }

    #[test]
    fn test_generate_auth_token_different_resources() {
        let key = "dGVzdC1rZXktZm9yLWNvc21vcy1kYg==";
        let date = "Sat, 07 Feb 2026 14:00:00 GMT";

        let dbs_token = generate_auth_token(key, "GET", "dbs", "", date).unwrap();
        let colls_token = generate_auth_token(key, "GET", "colls", "dbs/mydb", date).unwrap();
        let docs_token =
            generate_auth_token(key, "GET", "docs", "dbs/mydb/colls/mycoll", date).unwrap();

        // Different resource types/links should produce different tokens
        assert_ne!(dbs_token, colls_token);
        assert_ne!(dbs_token, docs_token);
        assert_ne!(colls_token, docs_token);
    }

    #[test]
    fn test_generate_auth_token_case_insensitive() {
        let key = "dGVzdC1rZXktZm9yLWNvc21vcy1kYg==";
        let date = "Sat, 07 Feb 2026 14:00:00 GMT";

        // Verb should be case-insensitive (lowercased internally)
        let token1 = generate_auth_token(key, "GET", "dbs", "", date).unwrap();
        let token2 = generate_auth_token(key, "get", "dbs", "", date).unwrap();

        assert_eq!(token1, token2);
    }

    #[test]
    fn test_database_info_from_json() {
        let json = serde_json::json!({
            "Databases": [
                {"id": "db1", "_rid": "abc"},
                {"id": "db2", "_rid": "def"}
            ]
        });

        let databases: Vec<DatabaseInfo> = json["Databases"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|db| {
                db["id"]
                    .as_str()
                    .map(|id| DatabaseInfo { id: id.to_string() })
            })
            .collect();

        assert_eq!(databases.len(), 2);
        assert_eq!(databases[0].id, "db1");
        assert_eq!(databases[1].id, "db2");
    }

    #[test]
    fn test_container_info_from_json() {
        let json = serde_json::json!({
            "DocumentCollections": [
                {
                    "id": "container1",
                    "partitionKey": {
                        "paths": ["/pk"],
                        "kind": "Hash"
                    }
                },
                {
                    "id": "container2",
                    "partitionKey": {
                        "paths": ["/tenant", "/user"],
                        "kind": "MultiHash"
                    }
                }
            ]
        });

        let containers: Vec<ContainerInfo> = json["DocumentCollections"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|c| {
                let id = c["id"].as_str()?;
                let paths = c["partitionKey"]["paths"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|p| p.as_str().map(|s| s.to_string()))
                            .collect()
                    })
                    .unwrap_or_default();
                Some(ContainerInfo {
                    id: id.to_string(),
                    partition_key_paths: paths,
                    client_encryption_policy: None,
                })
            })
            .collect();

        assert_eq!(containers.len(), 2);
        assert_eq!(containers[0].id, "container1");
        assert_eq!(containers[0].partition_key_paths, vec!["/pk"]);
        assert_eq!(containers[1].id, "container2");
        assert_eq!(containers[1].partition_key_paths, vec!["/tenant", "/user"]);
    }

    #[test]
    fn test_http_client_lazy_init() {
        // Just verify the client can be accessed (lazy initialization)
        let _ = &*HTTP_CLIENT;
        // If we get here, the client was successfully created
    }

    #[test]
    fn test_emulator_client_lazy_init() {
        let _ = &*EMULATOR_HTTP_CLIENT;
    }

    /// Certificate validation is only relaxed for emulator hosts; every other
    /// endpoint must keep using the strict client.
    #[test]
    fn test_client_for_selects_strict_client_for_production_endpoints() {
        for endpoint in [
            "https://acct.documents.azure.com:443/",
            "https://localhost.evil.com/",
            "https://localhost@evil.com/",
            "not-a-url",
        ] {
            assert!(
                std::ptr::eq(client_for(endpoint), &*HTTP_CLIENT),
                "{} should use the certificate-validating client",
                endpoint
            );
        }
    }

    #[test]
    fn test_client_for_selects_emulator_client_for_emulator_endpoints() {
        for endpoint in [
            "https://localhost:8081/",
            "https://127.0.0.1:8081/",
            "https://[::1]:8081/",
        ] {
            assert!(
                std::ptr::eq(client_for(endpoint), &*EMULATOR_HTTP_CLIENT),
                "{} should use the emulator client",
                endpoint
            );
        }
    }

    #[test]
    fn test_endpoint_trimming() {
        let endpoint1 = "https://test.documents.azure.com:443/";
        let endpoint2 = "https://test.documents.azure.com:443";

        assert_eq!(
            endpoint1.trim_end_matches('/'),
            endpoint2.trim_end_matches('/')
        );
    }

    #[test]
    fn test_build_create_container_body_minimal() {
        let body = build_create_container_body("items", &[String::from("/pk")], None, None, None);

        assert_eq!(body["id"].as_str(), Some("items"));
        assert_eq!(body["partitionKey"]["paths"][0].as_str(), Some("/pk"));
        assert_eq!(body["partitionKey"]["kind"].as_str(), Some("Hash"));
        assert!(body.get("defaultTtl").is_none());
        assert!(body.get("indexingPolicy").is_none());
        assert!(body.get("uniqueKeyPolicy").is_none());
    }

    #[test]
    fn test_build_create_container_body_full_options_and_multihash() {
        let indexing = serde_json::json!({
            "indexingMode": "consistent",
            "automatic": true
        });
        let unique_keys = serde_json::json!({
            "uniqueKeys": [{ "paths": ["/email"] }]
        });

        let body = build_create_container_body(
            "users",
            &[String::from("/tenantId"), String::from("/userId")],
            Some(3600),
            Some(&indexing),
            Some(&unique_keys),
        );

        assert_eq!(body["partitionKey"]["kind"].as_str(), Some("MultiHash"));
        assert_eq!(body["defaultTtl"].as_i64(), Some(3600));
        assert_eq!(
            body["indexingPolicy"]["indexingMode"].as_str(),
            Some("consistent")
        );
        assert_eq!(
            body["uniqueKeyPolicy"]["uniqueKeys"][0]["paths"][0].as_str(),
            Some("/email")
        );
    }

    #[test]
    fn test_build_replace_container_body_preserves_supported_fields() {
        let existing = serde_json::json!({
            "id": "items",
            "partitionKey": { "paths": ["/pk"], "kind": "Hash", "version": 2 },
            "defaultTtl": 3600,
            "uniqueKeyPolicy": { "uniqueKeys": [{ "paths": ["/email"] }] },
            "_etag": "\"abcd\""
        });
        let new_policy = serde_json::json!({
            "indexingMode": "consistent",
            "automatic": true,
            "includedPaths": [{ "path": "/*" }],
            "excludedPaths": [{ "path": "/\"_etag\"/?" }]
        });

        let body = build_replace_container_body(
            &existing,
            &ContainerReplaceOverrides {
                indexing_policy: Some(&new_policy),
                ..ContainerReplaceOverrides::default()
            },
        )
        .expect("replace body");
        assert_eq!(body["id"].as_str(), Some("items"));
        assert_eq!(body["partitionKey"]["paths"][0].as_str(), Some("/pk"));
        assert_eq!(body["defaultTtl"].as_i64(), Some(3600));
        assert_eq!(
            body["uniqueKeyPolicy"]["uniqueKeys"][0]["paths"][0].as_str(),
            Some("/email")
        );
        assert_eq!(
            body["indexingPolicy"]["excludedPaths"][0]["path"].as_str(),
            Some("/\"_etag\"/?")
        );
        assert!(body.get("_etag").is_none());
    }

    #[test]
    fn test_build_replace_container_body_preserves_geospatial_config() {
        // An indexing-policy edit must not silently flip a Geometry container back
        // to the Geography default, which a missing field on the PUT would do.
        let existing = serde_json::json!({
            "id": "items",
            "partitionKey": { "paths": ["/pk"], "kind": "Hash" },
            "geospatialConfig": { "type": "Geometry" }
        });

        let body = build_replace_container_body(
            &existing,
            &ContainerReplaceOverrides {
                indexing_policy: Some(&serde_json::json!({ "indexingMode": "consistent" })),
                ..ContainerReplaceOverrides::default()
            },
        )
        .expect("replace body");

        assert_eq!(body["geospatialConfig"]["type"].as_str(), Some("Geometry"));
    }

    #[test]
    fn test_build_replace_container_body_applies_settings_overrides() {
        let existing = serde_json::json!({
            "id": "items",
            "partitionKey": { "paths": ["/pk"], "kind": "Hash" },
            "defaultTtl": 3600,
            "indexingPolicy": { "indexingMode": "consistent" },
            "geospatialConfig": { "type": "Geography" }
        });

        let body = build_replace_container_body(
            &existing,
            &ContainerReplaceOverrides {
                default_ttl: Some(Some(-1)),
                geospatial_type: Some("Geometry"),
                ..ContainerReplaceOverrides::default()
            },
        )
        .expect("replace body");

        assert_eq!(body["defaultTtl"].as_i64(), Some(-1));
        assert_eq!(body["geospatialConfig"]["type"].as_str(), Some("Geometry"));
        // The indexing policy was not part of this edit and must survive it.
        assert_eq!(
            body["indexingPolicy"]["indexingMode"].as_str(),
            Some("consistent")
        );
    }

    #[test]
    fn test_build_replace_container_body_drops_the_ttl_when_turned_off() {
        // Cosmos DB reads "time to live off" as the field being absent; sending a
        // null instead is rejected.
        let existing = serde_json::json!({
            "id": "items",
            "partitionKey": { "paths": ["/pk"], "kind": "Hash" },
            "defaultTtl": 3600
        });

        let body = build_replace_container_body(
            &existing,
            &ContainerReplaceOverrides {
                default_ttl: Some(None),
                ..ContainerReplaceOverrides::default()
            },
        )
        .expect("replace body");

        assert!(body.get("defaultTtl").is_none());
    }

    #[test]
    fn test_parse_offer_throughput_autoscale_offerautopilotsettings() {
        let offer = serde_json::json!({
            "content": {
                "offerAutopilotSettings": {
                    "maxThroughput": 5000
                }
            }
        });
        let parsed = parse_offer_throughput(&offer);
        match parsed {
            Some(ThroughputConfig::Autoscale { max_rus }) => assert_eq!(max_rus, 5000),
            _ => panic!("expected autoscale throughput"),
        }
    }

    #[test]
    fn test_parse_offer_throughput_autoscale_autopilotsettings() {
        let offer = serde_json::json!({
            "content": {
                "autopilotSettings": {
                    "maxThroughput": 8000
                }
            }
        });
        let parsed = parse_offer_throughput(&offer);
        match parsed {
            Some(ThroughputConfig::Autoscale { max_rus }) => assert_eq!(max_rus, 8000),
            _ => panic!("expected autoscale throughput"),
        }
    }

    #[test]
    fn test_parse_offer_throughput_manual_from_content() {
        let offer = serde_json::json!({
            "content": {
                "offerThroughput": 1200
            }
        });
        let parsed = parse_offer_throughput(&offer);
        match parsed {
            Some(ThroughputConfig::Manual { rus }) => assert_eq!(rus, 1200),
            _ => panic!("expected manual throughput"),
        }
    }

    #[test]
    fn test_parse_offer_throughput_manual_from_root() {
        let offer = serde_json::json!({
            "offerThroughput": 650
        });
        let parsed = parse_offer_throughput(&offer);
        match parsed {
            Some(ThroughputConfig::Manual { rus }) => assert_eq!(rus, 650),
            _ => panic!("expected manual throughput"),
        }
    }

    #[test]
    fn test_parse_offer_throughput_none_when_missing() {
        let offer = serde_json::json!({
            "content": {
                "somethingElse": true
            }
        });
        let parsed = parse_offer_throughput(&offer);
        assert!(parsed.is_none());
    }

    #[test]
    fn test_build_replace_container_body_missing_id_returns_error() {
        let existing = serde_json::json!({
            "partitionKey": { "paths": ["/pk"], "kind": "Hash" }
        });
        let new_policy = serde_json::json!({ "indexingMode": "consistent" });
        let err = build_replace_container_body(
            &existing,
            &ContainerReplaceOverrides {
                indexing_policy: Some(&new_policy),
                ..ContainerReplaceOverrides::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[test]
    fn test_build_replace_container_body_missing_partition_key_returns_error() {
        let existing = serde_json::json!({
            "id": "items"
        });
        let new_policy = serde_json::json!({ "indexingMode": "consistent" });
        let err = build_replace_container_body(
            &existing,
            &ContainerReplaceOverrides {
                indexing_policy: Some(&new_policy),
                ..ContainerReplaceOverrides::default()
            },
        )
        .unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn test_rest_functions_fail_fast_with_invalid_master_key_encoding() {
        let profile = key_profile(
            "https://example.documents.azure.com:443/",
            "###not-base64###",
        );

        assert!(matches!(
            list_databases_rest(&profile).await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            list_containers_rest(&profile, "db1").await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            get_container_rest(&profile, "db1", "c1").await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            delete_database_rest(&profile, "db1").await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            delete_container_rest(&profile, "db1", "c1").await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            create_database_rest(&profile, "db1", None).await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            create_container_rest(
                &profile,
                "db1",
                &ContainerDefinition::new("c1", &[String::from("/pk")])
            )
            .await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            get_container_throughput_rest(&profile, "rid").await,
            Err(AppError::Connection(_))
        ));
        assert!(matches!(
            replace_container_indexing_policy_rest(
                &profile,
                "db1",
                "c1",
                &serde_json::json!({"id":"c1","partitionKey":{"paths":["/pk"],"kind":"Hash"}}),
                &serde_json::json!({"indexingMode":"consistent"})
            )
            .await,
            Err(AppError::Connection(_))
        ));
    }
}
