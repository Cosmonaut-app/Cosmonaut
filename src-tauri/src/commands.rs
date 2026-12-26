use azure_data_cosmos::{models::PartitionKeyValue, PartitionKey};
use chrono::{SecondsFormat, Utc};
use futures::StreamExt;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;
use tauri::{AppHandle, Emitter, Manager, Runtime};

use crate::ai_query::settings::{self as ai_settings, AiSettingsInfo, SaveAiSettingsRequest};
use crate::ai_query::{self, AiQueryRequest, AiQueryResult, SharedAiProvider};
use crate::always_encrypted;
use crate::azure_cli;
use crate::cosmos::CosmosClientCache;
use crate::cosmos_api::{CosmosApi, SharedCosmosApi};
use crate::dashboard::{self, AccountDashboard};
use crate::error::AppError;
use crate::jobs::{self, CancellationRegistry};
use crate::load_advisor::LoadReport;
use crate::metric_catalog::{self, MetricCatalog};
use crate::models::*;
use crate::rest_api;
use crate::store;

type CmdResult<T> = Result<T, AppError>;

/// The managed data-plane handle.
///
/// Commands never touch `rest_api` or the SDK directly; going through this
/// accessor is what lets tests run them against an in-memory fake.
fn cosmos_api<R: Runtime>(app: &AppHandle<R>) -> SharedCosmosApi {
    app.state::<SharedCosmosApi>().inner().clone()
}

/// The managed SDK client cache, whose entries are evicted when a connection
/// changes or is deleted.
///
/// Registered as an `Arc` by [`crate::cosmos_api::manage_cosmos_state`]; asking
/// for the bare type instead panics inside the command, which the frontend sees
/// as a call that never returns.
fn client_cache<R: Runtime>(app: &AppHandle<R>) -> Arc<CosmosClientCache> {
    app.state::<Arc<CosmosClientCache>>().inner().clone()
}

/// The registry long-running jobs poll for cancellation.
fn jobs<R: Runtime>(app: &AppHandle<R>) -> Arc<CancellationRegistry> {
    app.state::<Arc<CancellationRegistry>>().inner().clone()
}

/// Ask the job currently writing to a container to stop.
///
/// Cancellation is cooperative: the running import notices before its next
/// document, so documents already written stay written. Returns whether a job
/// was actually running to cancel.
#[tauri::command]
pub async fn cancel_container_job<R: Runtime>(
    app: AppHandle<R>,
    ident: ContainerIdentifier,
) -> CmdResult<bool> {
    Ok(jobs(&app).cancel(&jobs::job_key(
        &ident.connection_id,
        &ident.database,
        &ident.container,
    )))
}

const CONTAINER_ACTION_PROGRESS_EVENT: &str = "container-action-progress";

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ContainerActionProgress {
    operation: String,
    stage: String,
    message: String,
    connection_id: String,
    database: String,
    container: String,
    processed: Option<usize>,
    total: Option<usize>,
}

/// Identifies which container a long-running operation is acting on.
///
/// Bundled so progress reporting does not thread three parallel string
/// parameters through every call site.
#[derive(Debug, Clone, Copy)]
struct ProgressTarget<'a> {
    connection_id: &'a str,
    database: &'a str,
    container: &'a str,
}

impl<'a> ProgressTarget<'a> {
    fn new(connection_id: &'a str, database: &'a str, container: &'a str) -> Self {
        Self {
            connection_id,
            database,
            container,
        }
    }
}

/// Emits a progress event to the frontend for a long-running container operation.
///
/// Delivery is best-effort: a closed window must not fail the operation itself.
fn emit_container_progress<R: Runtime>(
    app: &AppHandle<R>,
    operation: &str,
    stage: &str,
    message: impl Into<String>,
    target: ProgressTarget<'_>,
    processed: Option<usize>,
    total: Option<usize>,
) {
    let payload =
        build_container_action_progress(operation, stage, message, target, processed, total);
    let _ = app.emit(CONTAINER_ACTION_PROGRESS_EVENT, payload);
}

fn build_container_action_progress(
    operation: &str,
    stage: &str,
    message: impl Into<String>,
    target: ProgressTarget<'_>,
    processed: Option<usize>,
    total: Option<usize>,
) -> ContainerActionProgress {
    ContainerActionProgress {
        operation: operation.to_string(),
        stage: stage.to_string(),
        message: message.into(),
        connection_id: target.connection_id.to_string(),
        database: target.database.to_string(),
        container: target.container.to_string(),
        processed,
        total,
    }
}

fn resolve_partition_key_paths(metadata_paths: &[String], fallback_path: &str) -> Vec<String> {
    if !metadata_paths.is_empty() {
        metadata_paths.to_vec()
    } else if fallback_path.trim().is_empty() {
        Vec::new()
    } else {
        vec![fallback_path.to_string()]
    }
}

async fn reject_encrypted_container_writes(
    api: &dyn CosmosApi,
    profile: &ConnectionProfile,
    database: &str,
    container: &str,
) -> CmdResult<()> {
    let container_json = api.get_container(profile, database, container).await?;
    if ClientEncryptionPolicy::from_container_json(&container_json).is_some() {
        return Err(AppError::InvalidInput(
            "This container uses Cosmos DB client-side encryption. Cosmonaut can inspect the encrypted paths, but it can't safely rewrite encrypted documents from the current Rust backend."
                .to_string(),
        ));
    }
    Ok(())
}

fn validate_duplicate_container_request(request: &DuplicateContainerRequest) -> CmdResult<()> {
    if request.source_container.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Source container name cannot be empty".to_string(),
        ));
    }
    if request.target_container.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Target container name cannot be empty".to_string(),
        ));
    }
    if request.source_container == request.target_container {
        return Err(AppError::InvalidInput(
            "Target container must be different from source container".to_string(),
        ));
    }
    Ok(())
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
struct AzureCliCosmosAccountRaw {
    id: String,
    name: String,
    resource_group: String,
    document_endpoint: String,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AzureCliCosmosAccount {
    pub id: String,
    pub name: String,
    pub resource_group: String,
    pub endpoint: String,
    pub subscription_id: Option<String>,
}

fn extract_subscription_id_from_resource_id(resource_id: &str) -> Option<String> {
    let mut parts = resource_id.split('/').peekable();
    while let Some(part) = parts.next() {
        if part.eq_ignore_ascii_case("subscriptions") {
            let next = parts.next().unwrap_or_default().trim();
            if !next.is_empty() {
                return Some(next.to_string());
            }
            return None;
        }
    }
    None
}

fn normalize_cosmos_endpoint(value: &str) -> String {
    value.trim().trim_end_matches('/').to_ascii_lowercase()
}

async fn list_cosmos_accounts_from_az() -> CmdResult<Vec<AzureCliCosmosAccount>> {
    let stdout = azure_cli::run(
        &["cosmosdb", "list", "--output", "json"],
        "list Cosmos accounts",
    )
    .await?;

    let raws: Vec<AzureCliCosmosAccountRaw> =
        serde_json::from_str(&stdout).map_err(|e| AppError::Serialization(e.to_string()))?;

    let mut accounts: Vec<AzureCliCosmosAccount> = raws
        .into_iter()
        .map(|raw| AzureCliCosmosAccount {
            subscription_id: extract_subscription_id_from_resource_id(&raw.id),
            id: raw.id,
            name: raw.name,
            resource_group: raw.resource_group,
            endpoint: raw.document_endpoint,
        })
        .collect();

    accounts.sort_by(|a, b| {
        a.name
            .to_ascii_lowercase()
            .cmp(&b.name.to_ascii_lowercase())
            .then_with(|| a.resource_group.cmp(&b.resource_group))
    });

    Ok(accounts)
}

fn resolve_cosmos_account_from_endpoint<'a>(
    accounts: &'a [AzureCliCosmosAccount],
    endpoint: &str,
) -> Option<&'a AzureCliCosmosAccount> {
    let normalized = normalize_cosmos_endpoint(endpoint);
    accounts
        .iter()
        .find(|a| normalize_cosmos_endpoint(&a.endpoint) == normalized)
}

fn azure_resource_from_account(account: &AzureCliCosmosAccount) -> CosmosAzureResource {
    CosmosAzureResource {
        id: account.id.clone(),
        account_name: account.name.clone(),
        resource_group: account.resource_group.clone(),
        subscription_id: account.subscription_id.clone(),
    }
}

#[tauri::command]
pub async fn list_cosmos_accounts_via_azure_cli() -> CmdResult<Vec<AzureCliCosmosAccount>> {
    list_cosmos_accounts_from_az().await
}

async fn get_cosmos_key_via_az_cli(
    resource_group: &str,
    account_name: &str,
    subscription_id: Option<&str>,
    use_secondary_key: bool,
) -> CmdResult<String> {
    let key_selector = if use_secondary_key {
        "secondaryMasterKey"
    } else {
        "primaryMasterKey"
    };

    let subscription_args = subscription_id
        .map(str::trim)
        .filter(|sub| !sub.is_empty())
        .map(|sub| vec!["--subscription", sub])
        .unwrap_or_default();

    azure_cli::run_non_empty_with(
        &[
            "cosmosdb",
            "keys",
            "list",
            "--resource-group",
            resource_group,
            "--name",
            account_name,
            "--query",
            key_selector,
            "--output",
            "tsv",
        ],
        &subscription_args,
        "fetch Cosmos DB key",
        "Azure CLI returned an empty Cosmos DB key",
    )
    .await
}

fn sanitize_decryption_profile(
    decryption_profile: Option<ConnectionDecryptionProfile>,
) -> CmdResult<Option<ConnectionDecryptionProfile>> {
    let Some(profile) = decryption_profile else {
        return Ok(None);
    };

    let auth_method = profile.auth_method.trim().to_string();
    let key_vault_key_id = profile.key_vault_key_id.trim().to_string();

    if auth_method.is_empty() && key_vault_key_id.is_empty() {
        return Ok(None);
    }

    if auth_method != "azureCli" {
        return Err(AppError::InvalidInput(
            "Only Azure CLI is currently supported for Always Encrypted connection helpers."
                .to_string(),
        ));
    }

    if key_vault_key_id.is_empty() {
        return Err(AppError::InvalidInput(
            "Key Vault key ID is required when decrypt preview is configured.".to_string(),
        ));
    }

    if !key_vault_key_id.starts_with("https://") || !key_vault_key_id.contains("/keys/") {
        return Err(AppError::InvalidInput(
            "Key Vault key ID must be a full Azure Key Vault key URI.".to_string(),
        ));
    }

    Ok(Some(ConnectionDecryptionProfile {
        auth_method,
        key_vault_key_id,
    }))
}

async fn validate_decryption_profile_via_az_cli(
    decryption_profile: &ConnectionDecryptionProfile,
) -> CmdResult<()> {
    if decryption_profile.auth_method != "azureCli" {
        return Err(AppError::InvalidInput(
            "Only Azure CLI is currently supported for Always Encrypted connection helpers."
                .to_string(),
        ));
    }

    azure_cli::run_non_empty(
        &[
            "keyvault",
            "key",
            "show",
            "--id",
            &decryption_profile.key_vault_key_id,
            "--query",
            "key.kid",
            "--output",
            "tsv",
        ],
        "validate the configured Key Vault key",
        "Azure CLI did not return a Key Vault key identifier for the configured decrypt profile.",
    )
    .await?;

    Ok(())
}

#[tauri::command]
pub async fn list_connections<R: Runtime>(app: AppHandle<R>) -> CmdResult<Vec<ConnectionInfo>> {
    store::list_connections(&app)
}

#[tauri::command]
pub async fn save_connection<R: Runtime>(
    app: AppHandle<R>,
    name: String,
    endpoint: String,
    key: String,
    auth_mode: Option<AuthMode>,
    decryption_profile: Option<ConnectionDecryptionProfile>,
    id: Option<String>,
) -> CmdResult<ConnectionInfo> {
    if name.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Connection name cannot be empty".to_string(),
        ));
    }
    if endpoint.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Endpoint URL cannot be empty".to_string(),
        ));
    }

    let profile_id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let existing_profile = store::get_connection(&app, &profile_id).ok();
    let resolved_decryption_profile = sanitize_decryption_profile(decryption_profile)?;
    let resolved_auth_mode = auth_mode.unwrap_or_default();
    // Entra ID connections carry no key. Any key the profile held before the
    // switch is dropped rather than left behind to be signed with later.
    let resolved_key = match resolved_auth_mode {
        AuthMode::EntraId => String::new(),
        AuthMode::Key => {
            if key.trim().is_empty() {
                match &existing_profile {
                    // A blank key on an existing key-auth profile means "keep
                    // the stored key" — the frontend never echoes it back.
                    Some(existing) if existing.auth_mode == AuthMode::Key => existing.key.clone(),
                    _ => {
                        return Err(AppError::InvalidInput(
                            "Account key is required for new connections".to_string(),
                        ))
                    }
                }
            } else {
                key
            }
        }
    };

    let preserved_azure_resource = existing_profile.as_ref().and_then(|profile| {
        if normalize_cosmos_endpoint(&profile.endpoint)
            == normalize_cosmos_endpoint(endpoint.trim())
        {
            profile.azure_resource.clone()
        } else {
            None
        }
    });
    let profile = ConnectionProfile {
        id: profile_id.clone(),
        name: name.trim().to_string(),
        endpoint: endpoint.trim().to_string(),
        key: resolved_key,
        auth_mode: resolved_auth_mode,
        decryption_profile: resolved_decryption_profile.clone(),
        azure_resource: preserved_azure_resource.clone(),
    };
    store::save_connection(&app, profile)?;

    // Evict cached client so it picks up new credentials
    let cache = client_cache(&app);
    let _ = cache.evict(&profile_id);

    Ok(ConnectionInfo {
        id: profile_id.clone(),
        name: name.trim().to_string(),
        endpoint: endpoint.trim().to_string(),
        auth_mode: resolved_auth_mode,
        decryption_profile: resolved_decryption_profile,
        azure_resource: preserved_azure_resource,
    })
}

/// Adds (or re-adds) the built-in read-only sample connection.
///
/// Fixed id, so calling it twice is idempotent, and its sentinel endpoint routes
/// every data-plane call to the in-app sample dataset.
#[tauri::command]
pub async fn add_sample_connection<R: Runtime>(app: AppHandle<R>) -> CmdResult<ConnectionInfo> {
    use crate::sample_api::{SAMPLE_CONNECTION_ID, SAMPLE_CONNECTION_NAME, SAMPLE_ENDPOINT};

    let profile = ConnectionProfile {
        id: SAMPLE_CONNECTION_ID.to_string(),
        name: SAMPLE_CONNECTION_NAME.to_string(),
        endpoint: SAMPLE_ENDPOINT.to_string(),
        key: String::new(),
        auth_mode: AuthMode::Key,
        decryption_profile: None,
        azure_resource: None,
    };

    store::save_connection(&app, profile.clone())?;

    Ok(ConnectionInfo::from(&profile))
}

// The parameter list is the IPC contract with the frontend, which passes these as
// named fields. Collapsing them into a request struct would require a matching
// frontend change that Tauri cannot type-check, so the flat signature stays.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
pub async fn save_connection_via_azure_cli<R: Runtime>(
    app: AppHandle<R>,
    name: String,
    endpoint: String,
    resource_group: String,
    account_name: String,
    subscription_id: Option<String>,
    use_secondary_key: Option<bool>,
    auth_mode: Option<AuthMode>,
    decryption_profile: Option<ConnectionDecryptionProfile>,
    id: Option<String>,
) -> CmdResult<ConnectionInfo> {
    if name.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Connection name cannot be empty".to_string(),
        ));
    }
    if endpoint.trim().is_empty() {
        return Err(AppError::InvalidInput(
            "Endpoint URL cannot be empty".to_string(),
        ));
    }
    let mut resolved_resource_group = resource_group.trim().to_string();
    let mut resolved_account_name = account_name.trim().to_string();
    let mut resolved_subscription_id = subscription_id
        .as_deref()
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(ToOwned::to_owned);

    let mut resolved_azure_resource = None;
    if resolved_resource_group.is_empty() || resolved_account_name.is_empty() {
        let accounts = list_cosmos_accounts_from_az().await?;
        let matched = resolve_cosmos_account_from_endpoint(&accounts, endpoint.trim()).ok_or_else(|| {
            AppError::InvalidInput(
                "Could not infer Cosmos account from endpoint. Select an account from dropdown or provide resource group and account name."
                    .to_string(),
            )
        })?;
        resolved_resource_group = matched.resource_group.clone();
        resolved_account_name = matched.name.clone();
        if resolved_subscription_id.is_none() {
            resolved_subscription_id = matched.subscription_id.clone();
        }
        resolved_azure_resource = Some(azure_resource_from_account(matched));
    }

    // Under Entra ID the account key is never fetched. Accounts with local
    // auth disabled still *have* keys, so retrieving one would succeed and
    // then be rejected on every data-plane call.
    let resolved_auth_mode = auth_mode.unwrap_or_default();
    let key = match resolved_auth_mode {
        AuthMode::EntraId => String::new(),
        AuthMode::Key => {
            get_cosmos_key_via_az_cli(
                &resolved_resource_group,
                &resolved_account_name,
                resolved_subscription_id.as_deref(),
                use_secondary_key.unwrap_or(false),
            )
            .await?
        }
    };

    let profile_id = id.unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let resolved_decryption_profile = sanitize_decryption_profile(decryption_profile)?;
    if resolved_azure_resource.is_none() {
        let id = if let Some(subscription_id) = &resolved_subscription_id {
            format!(
                "/subscriptions/{}/resourceGroups/{}/providers/Microsoft.DocumentDB/databaseAccounts/{}",
                subscription_id, resolved_resource_group, resolved_account_name
            )
        } else {
            String::new()
        };
        if !id.is_empty() {
            resolved_azure_resource = Some(CosmosAzureResource {
                id,
                account_name: resolved_account_name.clone(),
                resource_group: resolved_resource_group.clone(),
                subscription_id: resolved_subscription_id.clone(),
            });
        }
    }
    let profile = ConnectionProfile {
        id: profile_id.clone(),
        name: name.trim().to_string(),
        endpoint: endpoint.trim().to_string(),
        key,
        auth_mode: resolved_auth_mode,
        decryption_profile: resolved_decryption_profile.clone(),
        azure_resource: resolved_azure_resource.clone(),
    };
    store::save_connection(&app, profile)?;

    let cache = client_cache(&app);
    let _ = cache.evict(&profile_id);

    Ok(ConnectionInfo {
        id: profile_id,
        name: name.trim().to_string(),
        endpoint: endpoint.trim().to_string(),
        auth_mode: resolved_auth_mode,
        decryption_profile: resolved_decryption_profile,
        azure_resource: resolved_azure_resource,
    })
}

#[tauri::command]
pub async fn delete_connection<R: Runtime>(app: AppHandle<R>, id: String) -> CmdResult<()> {
    let cache = client_cache(&app);
    let _ = cache.evict(&id);
    store::delete_connection(&app, &id)
}

/// Turns a bare Cosmos 403 on an Entra ID connection into actionable advice.
///
/// Signing in with `az` is necessary but not sufficient for data-plane access:
/// the principal also needs a Cosmos DB data-plane role assignment, which is
/// separate from any control-plane role such as Owner. Cosmos reports the gap
/// as an unadorned 403, which reads like a bug rather than a missing grant.
fn explain_rbac_denial(profile: &ConnectionProfile, error: AppError) -> AppError {
    let is_forbidden = matches!(&error, AppError::Cosmos(message) if message.starts_with("403"));
    if profile.auth_mode != AuthMode::EntraId || !is_forbidden {
        return error;
    }

    let account = profile
        .azure_resource
        .as_ref()
        .map(|resource| resource.account_name.as_str())
        .unwrap_or("<account>");

    AppError::Connection(format!(
        "Signed in to Azure, but this identity has no Cosmos DB data-plane role on the account. \
         Control-plane roles such as Owner do not grant data access. Assign the built-in \
         Cosmos DB Data Contributor role, for example:\n\n\
         az cosmosdb sql role assignment create --account-name {} --resource-group <group> \
         --role-definition-id 00000000-0000-0000-0000-000000000002 \
         --principal-id $(az ad signed-in-user show --query id -o tsv) --scope \"/\"\n\n\
         Original error: {}",
        account, error
    ))
}

#[tauri::command]
pub async fn test_connection<R: Runtime>(app: AppHandle<R>, id: String) -> CmdResult<bool> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &id)?;

    // Use REST API to verify connectivity by listing databases
    let _databases = api
        .list_databases(&profile)
        .await
        .map_err(|e| explain_rbac_denial(&profile, e))?;

    // Also ensure the client can be created for future queries
    api.ensure_client_available(&profile).await?;

    if let Some(decryption_profile) = &profile.decryption_profile {
        validate_decryption_profile_via_az_cli(decryption_profile).await?;
    }

    Ok(true)
}

#[tauri::command]
pub async fn list_databases<R: Runtime>(
    app: AppHandle<R>,
    connection_id: String,
) -> CmdResult<Vec<DatabaseInfo>> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &connection_id)?;

    // Use direct REST API to list databases (more reliable than SDK query)
    api.list_databases(&profile).await
}

#[tauri::command]
pub async fn list_containers<R: Runtime>(
    app: AppHandle<R>,
    connection_id: String,
    database: String,
) -> CmdResult<Vec<ContainerInfo>> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &connection_id)?;

    // Use direct REST API to list containers (SDK query_containers has a bug)
    api.list_containers(&profile, &database).await
}

async fn resolve_azure_resource_for_connection<R: Runtime>(
    app: &AppHandle<R>,
    profile: &ConnectionProfile,
) -> CmdResult<CosmosAzureResource> {
    if let Some(resource) = &profile.azure_resource {
        if !resource.id.trim().is_empty() {
            return Ok(resource.clone());
        }
    }

    let accounts = list_cosmos_accounts_from_az().await?;
    let matched = resolve_cosmos_account_from_endpoint(&accounts, &profile.endpoint).ok_or_else(|| {
        AppError::InvalidInput(
            "Could not resolve this Cosmos endpoint to an Azure resource. Reconnect with Azure CLI or ensure 'az cosmosdb list' can see the account."
                .to_string(),
        )
    })?;
    let resource = azure_resource_from_account(matched);

    let mut updated = profile.clone();
    updated.azure_resource = Some(resource.clone());
    store::save_connection(app, updated)?;

    Ok(resource)
}

fn default_usage_metrics() -> Vec<String> {
    vec![
        "TotalRequestUnits".to_string(),
        "NormalizedRUConsumption".to_string(),
        "TotalRequests".to_string(),
        "DataUsage".to_string(),
        "IndexUsage".to_string(),
    ]
}

fn usage_timespan(value: &str) -> CmdResult<String> {
    let trimmed = value.trim();
    if trimmed.contains('/') {
        return Ok(trimmed.replace("+00:00", "Z"));
    }

    match trimmed {
        "PT1H" | "PT6H" | "PT24H" | "P1D" | "P7D" => Ok(trimmed.to_string()),
        _ => {
            let end = Utc::now();
            let timespan = match trimmed {
                "1h" => Some(format!(
                    "{}/{}",
                    (end - chrono::Duration::hours(1)).to_rfc3339_opts(SecondsFormat::Secs, true),
                    end.to_rfc3339_opts(SecondsFormat::Secs, true)
                )),
                "6h" => Some(format!(
                    "{}/{}",
                    (end - chrono::Duration::hours(6)).to_rfc3339_opts(SecondsFormat::Secs, true),
                    end.to_rfc3339_opts(SecondsFormat::Secs, true)
                )),
                "24h" => Some(format!(
                    "{}/{}",
                    (end - chrono::Duration::days(1)).to_rfc3339_opts(SecondsFormat::Secs, true),
                    end.to_rfc3339_opts(SecondsFormat::Secs, true)
                )),
                "7d" => Some(format!(
                    "{}/{}",
                    (end - chrono::Duration::days(7)).to_rfc3339_opts(SecondsFormat::Secs, true),
                    end.to_rfc3339_opts(SecondsFormat::Secs, true)
                )),
                _ => None,
            };
            timespan.ok_or_else(|| {
                AppError::InvalidInput(
                    "Unsupported metrics timespan. Use PT1H, PT6H, PT24H, P1D, or P7D.".to_string(),
                )
            })
        }
    }
}

fn escape_monitor_filter_value(value: &str) -> String {
    value.replace('\'', "''")
}

fn usage_filter(database: Option<&str>, container: Option<&str>) -> Option<String> {
    let mut parts = Vec::new();
    if let Some(database) = database.map(str::trim).filter(|value| !value.is_empty()) {
        parts.push(format!(
            "DatabaseName eq '{}'",
            escape_monitor_filter_value(database)
        ));
    }
    if let Some(container) = container.map(str::trim).filter(|value| !value.is_empty()) {
        parts.push(format!(
            "CollectionName eq '{}'",
            escape_monitor_filter_value(container)
        ));
    }
    if parts.is_empty() {
        None
    } else {
        Some(parts.join(" and "))
    }
}

fn dimension_value(metadata: &serde_json::Value, key: &str) -> Option<String> {
    metadata
        .as_array()?
        .iter()
        .find(|entry| {
            entry["name"]["value"]
                .as_str()
                .map(|name| name.eq_ignore_ascii_case(key))
                .unwrap_or(false)
        })
        .and_then(|entry| entry["value"].as_str())
        .map(|value| value.to_string())
}

/// The first of `keys` the series was split by.
///
/// Azure Monitor names the operation dimension `OperationType` on the metrics
/// this app reads, but older API versions and some metric definitions return it
/// as `Operation`. Looking for one name only silently drops the split.
fn any_dimension_value(metadata: &serde_json::Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|key| dimension_value(metadata, key))
        .filter(|value| !value.trim().is_empty())
}

fn number_field(value: &serde_json::Value, key: &str) -> Option<f64> {
    value.get(key).and_then(|field| field.as_f64())
}

fn flatten_usage_metrics(
    response: &serde_json::Value,
    fallback_database: Option<&str>,
    fallback_container: Option<&str>,
) -> Vec<UsageMetricPoint> {
    let mut points = Vec::new();
    let Some(metrics) = response["value"].as_array() else {
        return points;
    };

    for metric in metrics {
        let metric_name = metric["name"]["value"]
            .as_str()
            .or_else(|| metric["name"]["localizedValue"].as_str())
            .unwrap_or("Unknown")
            .to_string();
        let unit = metric["unit"].as_str().map(|value| value.to_string());
        let Some(timeseries) = metric["timeseries"].as_array() else {
            continue;
        };

        for series in timeseries {
            let metadata = &series["metadatavalues"];
            let database = dimension_value(metadata, "DatabaseName")
                .or_else(|| fallback_database.map(|value| value.to_string()));
            let container = dimension_value(metadata, "CollectionName")
                .or_else(|| fallback_container.map(|value| value.to_string()));
            let operation = any_dimension_value(metadata, &["OperationType", "Operation"]);
            let status_code = dimension_value(metadata, "StatusCode");
            let region = dimension_value(metadata, "Region");

            let Some(data) = series["data"].as_array() else {
                continue;
            };
            for datum in data {
                let Some(timestamp) = datum["timeStamp"].as_str() else {
                    continue;
                };
                if number_field(datum, "total").is_none()
                    && number_field(datum, "average").is_none()
                    && number_field(datum, "maximum").is_none()
                    && number_field(datum, "count").is_none()
                {
                    continue;
                }
                points.push(UsageMetricPoint {
                    timestamp: timestamp.to_string(),
                    metric: metric_name.clone(),
                    unit: unit.clone(),
                    total: number_field(datum, "total"),
                    average: number_field(datum, "average"),
                    maximum: number_field(datum, "maximum"),
                    count: number_field(datum, "count"),
                    database: database.clone(),
                    container: container.clone(),
                    operation: operation.clone(),
                    status_code: status_code.clone(),
                    region: region.clone(),
                });
            }
        }
    }

    points
}

#[tauri::command]
pub async fn get_usage_metrics<R: Runtime>(
    app: AppHandle<R>,
    request: UsageMetricsRequest,
) -> CmdResult<UsageMetricsResponse> {
    let profile = store::get_connection(&app, &request.connection_id)?;
    let api = cosmos_api(&app);
    let resource = resolve_azure_resource_for_connection(&app, &profile).await?;
    let timespan = usage_timespan(&request.timespan)?;
    let wanted = if request.metrics.is_empty() {
        default_usage_metrics()
    } else {
        request.metrics
    };

    // Built from what the account publishes. Asking for a metric it does not
    // have, or an aggregation a metric does not support, fails the whole
    // request — which is what left the request charts reading zero while the
    // storage charts beside them worked.
    let catalog = metric_catalog(&api, &resource.id).await;
    let filter = usage_filter(request.database.as_deref(), request.container.as_deref());
    let (points, notes) = read_metrics(
        &api,
        &catalog,
        &resource.id,
        &wanted.iter().map(String::as_str).collect::<Vec<_>>(),
        &timespan,
        &request.interval,
        filter.as_deref(),
        request.database.as_deref(),
        request.container.as_deref(),
    )
    .await;

    Ok(UsageMetricsResponse {
        resource,
        timespan,
        interval: request.interval,
        points,
        notes,
    })
}

/// Reads the account's metric catalog, or an empty one.
///
/// An empty catalog is not a failure: requests built from it simply omit the
/// aggregation parameter, which asks Azure for each metric's primary. Failing
/// the read because the definitions could not be listed would be worse than the
/// bug this exists to fix.
async fn metric_catalog(api: &SharedCosmosApi, resource_id: &str) -> MetricCatalog {
    match api
        .fetch_azure_monitor_metric_definitions(resource_id)
        .await
    {
        Ok(body) => MetricCatalog::from_response(&body),
        Err(_) => MetricCatalog::default(),
    }
}

/// Reads a set of metrics, in as many requests as their aggregations demand.
///
/// One request carries one aggregation list for every metric in it, and an
/// aggregation a metric does not publish fails that request outright — so the
/// metrics are grouped by what can be asked for together. Returns the flattened
/// points, plus a note for anything that could not be read; a group that fails
/// does not take the others with it.
#[allow(clippy::too_many_arguments)]
async fn read_metrics(
    api: &SharedCosmosApi,
    catalog: &MetricCatalog,
    resource_id: &str,
    metrics: &[&str],
    timespan: &str,
    interval: &str,
    filter: Option<&str>,
    database: Option<&str>,
    container: Option<&str>,
) -> (Vec<UsageMetricPoint>, Vec<String>) {
    let mut points = Vec::new();
    let mut notes = Vec::new();

    for group in catalog.group_for_request(
        metrics.iter().copied(),
        &metric_catalog::USEFUL_AGGREGATIONS,
    ) {
        let mut params = vec![
            ("api-version", "2018-01-01".to_string()),
            ("timespan", timespan.to_string()),
            ("interval", interval.to_string()),
            ("metricnames", group.metrics.join(",")),
        ];
        // Omitted deliberately when the catalog has nothing to say: Azure reads
        // a missing `aggregation` as "the primary one", which every metric has.
        if !group.aggregations.is_empty() {
            params.push(("aggregation", group.aggregations.join(",")));
        }
        if let Some(filter) = filter {
            params.push(("$filter", filter.to_string()));
        }

        match api.fetch_azure_monitor_metrics(resource_id, &params).await {
            Ok(body) => {
                notes.extend(metric_catalog::response_errors(&body));
                points.extend(flatten_usage_metrics(&body, database, container));
            }
            Err(err) => notes.push(format!(
                "{} could not be read ({err}).",
                group.metrics.join(", ")
            )),
        }
    }

    (points, notes)
}

/// Reads the account-wide panels.
///
/// One Azure Monitor request per panel rather than one for everything: the
/// panels want different aggregations, different dimension splits and — for
/// service availability — a different interval, and Azure Monitor rejects a
/// request whose split does not apply to every metric named in it. Per-panel
/// requests also mean an account that does not publish one metric loses that
/// panel instead of the dashboard.
#[tauri::command]
pub async fn get_account_dashboard<R: Runtime>(
    app: AppHandle<R>,
    request: AccountDashboardRequest,
) -> CmdResult<AccountDashboard> {
    let profile = store::get_connection(&app, &request.connection_id)?;
    let api = cosmos_api(&app);
    let resource = resolve_azure_resource_for_connection(&app, &profile).await?;
    let timespan = usage_timespan(&request.timespan)?;

    let catalog = metric_catalog(&api, &resource.id).await;
    let mut panels = Vec::new();
    let mut degraded = Vec::new();

    for spec in dashboard::PANELS {
        let interval = dashboard::interval_for(spec, &request.interval);

        // A panel whose metrics the account does not publish is skipped rather
        // than requested: Azure answers a request naming an unknown metric with
        // an error for the whole request.
        if catalog
            .known_metrics(spec.metrics.iter().copied())
            .is_empty()
        {
            degraded.push(format!("{} is not published by this account.", spec.title));
            continue;
        }

        let filter = [spec.split.filter_clause(), spec.filter]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" and ");

        let (points, notes) = read_metrics(
            &api,
            &catalog,
            &resource.id,
            spec.metrics,
            &timespan,
            &interval,
            (!filter.is_empty()).then_some(filter.as_str()),
            None,
            None,
        )
        .await;

        let failed = points.is_empty() && !notes.is_empty();
        degraded.extend(
            notes
                .into_iter()
                .map(|note| format!("{}: {note}", spec.title)),
        );
        // A panel that produced nothing *and* reported a problem is a panel that
        // could not be read. Showing it as "no datapoints" would say the account
        // was idle.
        if !failed {
            panels.push(dashboard::build_panel(spec, &interval, &points));
        }
    }

    Ok(AccountDashboard {
        account_name: resource.account_name,
        timespan,
        interval: request.interval,
        panels,
        degraded,
    })
}

/// Metrics the advisor reads without a dimension split.
///
/// These are gauges and totals for the scope as a whole. Splitting them by
/// status code would multiply the series for no gain, and Azure Monitor rejects
/// the split outright on the storage gauges.
const LOAD_ADVISOR_SCOPE_METRICS: [&str; 4] = [
    "TotalRequestUnits",
    "NormalizedRUConsumption",
    "DataUsage",
    "IndexUsage",
];

/// Dimension splits of `TotalRequests`, in the order they are attempted.
///
/// The first gives both the throttle rate and the read/write mix. Not every
/// account exposes both dimensions on this metric, and Azure Monitor answers a
/// split it does not support with a 400 for the whole request — so the advisor
/// walks down to the splits it can get rather than losing the metric entirely.
const LOAD_ADVISOR_REQUEST_SPLITS: [&str; 3] = [
    "StatusCode eq '*' and OperationType eq '*'",
    "StatusCode eq '*'",
    "",
];

/// Joins the scope filter with a dimension split, either of which may be empty.
fn combine_filters(scope: Option<&str>, split: &str) -> Option<String> {
    match (scope, split.trim()) {
        (Some(scope), "") => Some(scope.to_string()),
        (Some(scope), split) => Some(format!("{scope} and {split}")),
        (None, "") => None,
        (None, split) => Some(split.to_string()),
    }
}

/// Reads the throughput provisioned for the scope, and the container's shape.
///
/// A container without its own throughput draws on the database's, so the
/// database value is the ceiling the workload is measured against; reporting
/// "no throughput" there would drop every capacity finding.
async fn load_advisor_context(
    api: &SharedCosmosApi,
    profile: &ConnectionProfile,
    database: &str,
    container: Option<&str>,
) -> (
    Option<ThroughputConfig>,
    crate::load_advisor::ContainerContext,
    Vec<String>,
) {
    let mut degraded = Vec::new();
    let mut context = crate::load_advisor::ContainerContext::default();
    let mut throughput = None;

    if let Some(container) = container {
        match api.get_container(profile, database, container).await {
            Ok(container_json) => {
                context = crate::load_advisor::container_context(&container_json);
                if let Some(rid) = container_json["_rid"].as_str() {
                    match api.get_container_throughput(profile, rid).await {
                        Ok(value) => throughput = value,
                        Err(err) => degraded.push(format!(
                            "Container throughput could not be read ({err}); capacity findings are \
                             based on usage alone."
                        )),
                    }
                }
            }
            Err(err) => degraded.push(format!(
                "The container's indexing policy could not be read ({err}); indexing findings are \
                 omitted."
            )),
        }
    }

    if throughput.is_none() {
        match api.get_database(profile, database).await {
            Ok(database_json) => {
                if let Some(rid) = database_json["_rid"].as_str() {
                    match api.get_resource_throughput(profile, rid).await {
                        Ok(value) => throughput = value,
                        Err(err) => degraded.push(format!(
                            "Database throughput could not be read ({err}); capacity findings are \
                             based on usage alone."
                        )),
                    }
                }
            }
            Err(err) => degraded.push(format!("The database could not be read ({err}).")),
        }
    }

    (throughput, context, degraded)
}

/// Reads a scope's load and reports what the numbers mean.
///
/// Separate from [`get_usage_metrics`], which exists to draw charts: this one
/// chooses its metrics and dimension splits to answer specific questions, and
/// reports which of them it could not answer.
#[tauri::command]
pub async fn analyze_cluster_load<R: Runtime>(
    app: AppHandle<R>,
    request: ClusterLoadRequest,
) -> CmdResult<LoadReport> {
    let profile = store::get_connection(&app, &request.connection_id)?;
    let api = cosmos_api(&app);
    let resource = resolve_azure_resource_for_connection(&app, &profile).await?;
    let timespan = usage_timespan(&request.timespan)?;
    let scope_filter = usage_filter(Some(&request.database), request.container.as_deref());

    // Both reads are built from the account's own metric definitions.
    // `TotalRequests` publishes no maximum, and asking for one is a 501 that
    // takes the request with it — which is exactly how the throttle rate went
    // missing.
    let catalog = metric_catalog(&api, &resource.id).await;

    let (mut points, mut degraded) = read_metrics(
        &api,
        &catalog,
        &resource.id,
        &LOAD_ADVISOR_SCOPE_METRICS,
        &timespan,
        &request.interval,
        combine_filters(scope_filter.as_deref(), "").as_deref(),
        Some(&request.database),
        request.container.as_deref(),
    )
    .await;

    // The request counter is read separately, because it is the one metric
    // whose dimension split the advisor negotiates.
    if catalog.known_metrics(["TotalRequests"]).is_empty() {
        degraded.push(
            "This account does not publish TotalRequests, so throttling and the read/write mix \
             are unavailable."
                .to_string(),
        );
    } else {
        for (attempt, split) in LOAD_ADVISOR_REQUEST_SPLITS.iter().enumerate() {
            let (split_points, notes) = read_metrics(
                &api,
                &catalog,
                &resource.id,
                &["TotalRequests"],
                &timespan,
                &request.interval,
                combine_filters(scope_filter.as_deref(), split).as_deref(),
                Some(&request.database),
                request.container.as_deref(),
            )
            .await;

            // A rejected split reads as no points at all, so the next narrower
            // one is tried rather than reporting an account with no traffic.
            if split_points.is_empty() && !notes.is_empty() {
                if attempt == LOAD_ADVISOR_REQUEST_SPLITS.len() - 1 {
                    degraded.extend(notes);
                }
                continue;
            }

            degraded.extend(notes);
            if attempt > 0 {
                degraded.push(match attempt {
                    1 => "The operation-type split was rejected, so the read/write mix is \
                          unavailable and indexing findings that depend on it are omitted."
                        .to_string(),
                    _ => "Request dimensions were rejected, so the throttle rate and the \
                          read/write mix are unavailable."
                        .to_string(),
                });
            }
            points.extend(split_points);
            break;
        }
    }

    let (throughput, context, context_degraded) = load_advisor_context(
        &api,
        &profile,
        &request.database,
        request.container.as_deref(),
    )
    .await;
    degraded.extend(context_degraded);

    let scope = match request.container.as_deref() {
        Some(container) => format!("{} / {}", request.database, container),
        None => request.database.clone(),
    };

    Ok(crate::load_advisor::analyze(
        &points,
        &timespan,
        &request.interval,
        &scope,
        throughput,
        &context,
        degraded,
    ))
}

fn partition_key_paths_from_container(container_json: &serde_json::Value) -> Vec<String> {
    container_json["partitionKey"]["paths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

fn indexing_path_count(container_json: &serde_json::Value, key: &str) -> usize {
    container_json["indexingPolicy"][key]
        .as_array()
        .map(|paths| paths.len())
        .unwrap_or(0)
}

fn unique_key_count(container_json: &serde_json::Value) -> usize {
    container_json["uniqueKeyPolicy"]["uniqueKeys"]
        .as_array()
        .map(|keys| keys.len())
        .unwrap_or(0)
}

#[tauri::command]
pub async fn review_database_configuration<R: Runtime>(
    app: AppHandle<R>,
    connection_id: String,
    database: String,
) -> CmdResult<DatabaseConfigurationReview> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &connection_id)?;

    let database_json = api.get_database(&profile, &database).await?;
    let database_throughput = if let Some(database_rid) = database_json["_rid"].as_str() {
        api.get_resource_throughput(&profile, database_rid).await?
    } else {
        None
    };

    let containers = api.list_containers(&profile, &database).await?;
    let mut container_reviews = Vec::with_capacity(containers.len());
    let mut shared_throughput_container_count = 0;
    let mut dedicated_throughput_container_count = 0;

    for container in containers {
        let container_json = api
            .get_container(&profile, &database, &container.id)
            .await?;
        let container_throughput = if let Some(container_rid) = container_json["_rid"].as_str() {
            api.get_container_throughput(&profile, container_rid)
                .await?
        } else {
            None
        };

        let throughput_source = if container_throughput.is_some() {
            dedicated_throughput_container_count += 1;
            ContainerThroughputSource::Dedicated
        } else if database_throughput.is_some() {
            shared_throughput_container_count += 1;
            ContainerThroughputSource::SharedDatabase
        } else {
            ContainerThroughputSource::None
        };
        let indexing_policy = &container_json["indexingPolicy"];

        container_reviews.push(ContainerConfigurationReview {
            id: container.id,
            partition_key_paths: partition_key_paths_from_container(&container_json),
            default_ttl: container_json["defaultTtl"].as_i64().map(|v| v as i32),
            throughput: container_throughput,
            throughput_source,
            indexing_mode: indexing_policy["indexingMode"]
                .as_str()
                .map(|v| v.to_string()),
            automatic_indexing: indexing_policy["automatic"].as_bool(),
            included_path_count: indexing_path_count(&container_json, "includedPaths"),
            excluded_path_count: indexing_path_count(&container_json, "excludedPaths"),
            unique_key_count: unique_key_count(&container_json),
            client_encryption_policy: ClientEncryptionPolicy::from_container_json(&container_json),
        });
    }

    container_reviews.sort_by_key(|a| a.id.to_ascii_lowercase());

    Ok(DatabaseConfigurationReview {
        id: database,
        throughput: database_throughput,
        container_count: container_reviews.len(),
        shared_throughput_container_count,
        dedicated_throughput_container_count,
        containers: container_reviews,
    })
}

#[tauri::command]
pub async fn create_database<R: Runtime>(
    app: AppHandle<R>,
    request: CreateDatabaseRequest,
) -> CmdResult<DatabaseInfo> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &request.connection_id)?;

    // Validation trims, so creation must too — otherwise a padded name passes
    // the check and creates a database whose id carries the whitespace.
    let database = request.database.trim().to_string();
    if database.is_empty() {
        return Err(AppError::InvalidInput(
            "Database name cannot be empty".to_string(),
        ));
    }

    if let Some(throughput) = &request.throughput {
        throughput.validate().map_err(AppError::InvalidInput)?;
    }

    api.create_database(&profile, &database, request.throughput.as_ref())
        .await?;

    Ok(DatabaseInfo { id: database })
}

#[tauri::command]
pub async fn create_container<R: Runtime>(
    app: AppHandle<R>,
    request: CreateContainerRequest,
) -> CmdResult<ContainerInfo> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &request.connection_id)?;

    let container = request.container.trim().to_string();
    if container.is_empty() {
        return Err(AppError::InvalidInput(
            "Container name cannot be empty".to_string(),
        ));
    }

    if request.partition_key_paths.is_empty() {
        return Err(AppError::InvalidInput(
            "At least one partition key path is required".to_string(),
        ));
    }

    if let Some(throughput) = &request.throughput {
        throughput.validate().map_err(AppError::InvalidInput)?;
    }

    for path in &request.partition_key_paths {
        if !path.starts_with('/') {
            return Err(AppError::InvalidInput(format!(
                "Partition key path must start with '/': {}",
                path
            )));
        }
    }

    api.create_container(
        &profile,
        &request.database,
        &rest_api::ContainerDefinition {
            throughput: request.throughput.as_ref(),
            ..rest_api::ContainerDefinition::new(&container, &request.partition_key_paths)
        },
    )
    .await?;

    Ok(ContainerInfo {
        id: container,
        partition_key_paths: request.partition_key_paths,
        client_encryption_policy: None,
    })
}

#[tauri::command]
pub async fn delete_database_resource<R: Runtime>(
    app: AppHandle<R>,
    connection_id: String,
    database: String,
) -> CmdResult<()> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &connection_id)?;
    api.delete_database(&profile, &database).await
}

#[tauri::command]
pub async fn delete_container_resource<R: Runtime>(
    app: AppHandle<R>,
    ident: ContainerIdentifier,
) -> CmdResult<()> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &ident.connection_id)?;
    api.delete_container(&profile, &ident.database, &ident.container)
        .await
}

/// Default maximum items to return from a query.
const DEFAULT_MAX_ITEMS: usize = 100;

/// Maximum allowed value for max_items to prevent resource exhaustion.
const MAX_ITEMS_LIMIT: usize = 10000;

fn normalize_metric_key(key: &str) -> String {
    key.chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

fn parse_partition_query_metrics(section: &str) -> HashMap<String, f64> {
    let trimmed = section.trim();
    if trimmed.is_empty() {
        return HashMap::new();
    }

    // Query metrics can be returned as "<partition>=k=v;..." or just "k=v;...".
    let body = if let Some((prefix, rest)) = trimmed.split_once('=') {
        let partition_like = !prefix.chars().any(|c| c.is_ascii_alphabetic()) && rest.contains('=');
        if partition_like {
            rest
        } else {
            trimmed
        }
    } else {
        trimmed
    };

    let mut values = HashMap::new();
    for pair in body.split(';') {
        let Some((raw_key, raw_value)) = pair.split_once('=') else {
            continue;
        };
        let key = normalize_metric_key(raw_key);
        let parsed = raw_value.trim().parse::<f64>();
        if let Ok(value) = parsed {
            values.insert(key, value);
        }
    }
    values
}

fn apply_query_metrics_header(stats: &mut QueryStats, raw_header: &str) {
    for section in raw_header.split(',') {
        let metrics = parse_partition_query_metrics(section);
        if metrics.is_empty() {
            continue;
        }

        let retrieved_count = metrics
            .get("retrieveddocumentcount")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let output_count = metrics
            .get("outputdocumentcount")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let retrieved_size = metrics
            .get("retrieveddocumentsize")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let output_size = metrics
            .get("outputdocumentsize")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let index_lookup = metrics
            .get("indexlookuptimeinms")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let doc_load = metrics
            .get("documentloadtimeinms")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let runtime = metrics
            .get("runtimeexecutiontimeinms")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let vm = metrics
            .get("vmexecutiontimeinms")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let query_engine = if runtime > 0.0 { runtime } else { vm };
        let system_fn = metrics
            .get("systemfunctionexecutetimeinms")
            .copied()
            .or_else(|| metrics.get("systemfunctionexecutiontimeinms").copied())
            .unwrap_or(0.0)
            .max(0.0);
        let udf = metrics
            .get("userdefinedfunctionexecutiontimeinms")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let doc_write = metrics
            .get("documentwritetimeinms")
            .copied()
            .unwrap_or(0.0)
            .max(0.0);
        let index_hit_ratio = metrics
            .get("indexhitratio")
            .copied()
            .unwrap_or(0.0)
            .clamp(0.0, 1.0);

        stats.retrieved_document_count += retrieved_count.round() as u64;
        stats.output_document_count += output_count.round() as u64;
        stats.retrieved_document_size += retrieved_size.round() as u64;
        stats.output_document_size += output_size.round() as u64;
        stats.index_lookup_time_ms += index_lookup;
        stats.document_load_time_ms += doc_load;
        stats.query_engine_execution_time_ms += query_engine;
        stats.system_function_execution_time_ms += system_fn;
        stats.user_defined_function_execution_time_ms += udf;
        stats.document_write_time_ms += doc_write;
        stats.index_hit_document_count += (retrieved_count * index_hit_ratio).round() as u64;
    }
}

fn estimate_documents_size_bytes(documents: &[serde_json::Value]) -> u64 {
    documents
        .iter()
        .map(|doc| serde_json::to_vec(doc).map(|v| v.len() as u64).unwrap_or(0))
        .sum()
}

#[tauri::command]
pub async fn execute_query<R: Runtime>(
    app: AppHandle<R>,
    request: QueryRequest,
) -> CmdResult<QueryResult> {
    // Validate max_items to prevent integer overflow and resource exhaustion
    let max_items = match request.max_items {
        Some(n) if n <= 0 => {
            return Err(AppError::InvalidInput(
                "max_items must be a positive integer".to_string(),
            ))
        }
        Some(n) => (n as usize).min(MAX_ITEMS_LIMIT),
        None => DEFAULT_MAX_ITEMS,
    };

    let profile = store::get_connection(&app, &request.connection_id)?;
    let api = cosmos_api(&app);

    let partition_key_value = request.partition_key_value.unwrap_or_default();
    // The query path takes the key as JSON because it goes over REST, where the
    // components are sent as a JSON array header rather than an SDK type.
    let partition_key = if partition_key_value.trim().is_empty() {
        None
    } else {
        Some(vec![serde_json::Value::String(partition_key_value)])
    };

    let mut pager = api
        .query_documents(
            &profile,
            &request.database,
            &request.container,
            &request.query,
            partition_key,
        )
        .await?;

    let mut documents = Vec::new();
    let mut total_request_charge = 0.0;
    let mut query_stats = QueryStats::default();
    let mut round_trips: u64 = 0;
    let mut has_more_results = false;

    let start = Instant::now();
    while let Some(page_result) = pager.next().await {
        let page = page_result?;
        round_trips += 1;

        if query_stats.activity_id.is_none() {
            query_stats.activity_id = page.activity_id.clone();
        }

        if let Some(charge) = page.request_charge {
            total_request_charge += charge;
            query_stats.request_charge += charge;
        }

        if let Some(query_metrics) = &page.query_metrics {
            apply_query_metrics_header(&mut query_stats, query_metrics);
        }

        let has_continuation = page.continuation.is_some();

        // Collect items from this page
        for item in page.items {
            documents.push(item);
            if documents.len() >= max_items {
                break;
            }
        }

        if documents.len() >= max_items {
            has_more_results = has_continuation;
            break;
        }
    }
    let duration_ms = start.elapsed().as_millis();

    let count = documents.len();
    let estimated_size = estimate_documents_size_bytes(&documents);
    query_stats.showing_results_from = if count > 0 { 1 } else { 0 };
    query_stats.showing_results_to = count;
    query_stats.round_trips = round_trips;
    query_stats.has_more_results = has_more_results;
    if query_stats.output_document_count == 0 {
        query_stats.output_document_count = count as u64;
    }
    if query_stats.retrieved_document_count == 0 {
        query_stats.retrieved_document_count = count as u64;
    }
    if query_stats.output_document_size == 0 {
        query_stats.output_document_size = estimated_size;
    }
    if query_stats.retrieved_document_size == 0 {
        query_stats.retrieved_document_size = estimated_size;
    }
    query_stats.request_charge = total_request_charge;

    let ru_per_sec = if duration_ms > 0 {
        total_request_charge / (duration_ms as f64 / 1000.0)
    } else {
        0.0
    };
    Ok(QueryResult {
        documents,
        count,
        request_charge: total_request_charge,
        duration_ms,
        ru_per_sec,
        query_stats,
    })
}

#[tauri::command]
pub async fn list_saved_queries<R: Runtime>(
    app: AppHandle<R>,
    connection_id: String,
) -> CmdResult<Vec<SavedQuery>> {
    store::list_saved_queries(&app, &connection_id)
}

#[tauri::command]
pub async fn save_saved_query<R: Runtime>(
    app: AppHandle<R>,
    request: SavedQueryRequest,
) -> CmdResult<SavedQuery> {
    let has_database = request.database.is_some();
    let has_container = request.container.is_some();
    if has_database ^ has_container {
        return Err(AppError::InvalidInput(
            "Saved queries must target a collection or a connection.".to_string(),
        ));
    }

    let id = request
        .id
        .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
    let query = SavedQuery {
        id,
        name: request.name,
        query: request.query,
        connection_id: request.connection_id,
        database: request.database,
        container: request.container,
        created_at: Utc::now().to_rfc3339(),
    };

    store::save_saved_query(&app, query)
}

#[tauri::command]
pub async fn delete_saved_query<R: Runtime>(app: AppHandle<R>, id: String) -> CmdResult<()> {
    store::delete_saved_query(&app, &id)
}

async fn read_document_from_connection<R: Runtime>(
    app: &AppHandle<R>,
    profile: &ConnectionProfile,
    ident: &DocumentIdentifier,
) -> CmdResult<serde_json::Value> {
    cosmos_api(app)
        .read_document(
            profile,
            &ident.database,
            &ident.container,
            vec![PartitionKeyValue::from(ident.partition_key_value.clone())],
            &ident.document_id,
        )
        .await
}

#[tauri::command]
pub async fn get_decrypted_document_preview<R: Runtime>(
    app: AppHandle<R>,
    ident: DocumentIdentifier,
) -> CmdResult<DecryptedDocumentPreview> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &ident.connection_id)?;
    let decryption_profile = profile.decryption_profile.as_ref().ok_or_else(|| {
        AppError::InvalidInput(
            "This connection does not have an Always Encrypted Key Vault key configured."
                .to_string(),
        )
    })?;
    let document = read_document_from_connection(&app, &profile, &ident).await?;
    let container_json = api
        .get_container(&profile, &ident.database, &ident.container)
        .await?;
    let policy = ClientEncryptionPolicy::from_container_json(&container_json).ok_or_else(|| {
        AppError::InvalidInput(
            "This container does not declare a Cosmos DB client encryption policy.".to_string(),
        )
    })?;

    always_encrypted::decrypt_document_preview(
        api.as_ref(),
        &profile,
        &ident.database,
        &document,
        &policy,
        decryption_profile,
    )
    .await
}

#[tauri::command]
pub async fn save_document<R: Runtime>(
    app: AppHandle<R>,
    connection_id: String,
    database: String,
    container: String,
    document: serde_json::Value,
    partition_key_value: String,
) -> CmdResult<serde_json::Value> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &connection_id)?;
    reject_encrypted_container_writes(api.as_ref(), &profile, &database, &container).await?;
    let doc_id = document["id"]
        .as_str()
        .ok_or_else(|| AppError::InvalidInput("Document must have an 'id' field".to_string()))?;
    let partition_key = vec![PartitionKeyValue::from(partition_key_value.clone())];

    api.upsert_document(
        &profile,
        &database,
        &container,
        partition_key.clone(),
        doc_id,
        &document,
    )
    .await?;

    // Read back the document to get the server-updated version
    api.read_document(&profile, &database, &container, partition_key, doc_id)
        .await
}

/// Update an existing document (strict replace — fails if document doesn't exist).
///
/// Uses `replace_item` instead of `upsert_item`, which ensures:
/// - 404 if the document was deleted by another client
/// - Proper conflict detection (no silent recreation)
#[tauri::command]
pub async fn update_document<R: Runtime>(
    app: AppHandle<R>,
    connection_id: String,
    database: String,
    container: String,
    document: serde_json::Value,
    partition_key_value: String,
) -> CmdResult<serde_json::Value> {
    let api = cosmos_api(&app);
    let doc_id = validate_document_id(&document)?;

    let profile = store::get_connection(&app, &connection_id)?;
    reject_encrypted_container_writes(api.as_ref(), &profile, &database, &container).await?;
    let partition_key = vec![PartitionKeyValue::from(partition_key_value.clone())];

    // Strict update: fails with 404 if the document doesn't exist.
    api.replace_document(
        &profile,
        &database,
        &container,
        partition_key.clone(),
        &doc_id,
        &document,
    )
    .await?;

    // Read back the server-updated version (with _ts, _etag refreshed)
    api.read_document(&profile, &database, &container, partition_key, &doc_id)
        .await
}

#[tauri::command]
pub async fn delete_document<R: Runtime>(
    app: AppHandle<R>,
    ident: DocumentIdentifier,
) -> CmdResult<()> {
    let profile = store::get_connection(&app, &ident.connection_id)?;

    cosmos_api(&app)
        .delete_document(
            &profile,
            &ident.database,
            &ident.container,
            vec![PartitionKeyValue::from(ident.partition_key_value.clone())],
            &ident.document_id,
        )
        .await
}

/// Export all documents from a container directly to a file (streaming).
/// This avoids loading all documents into memory - supports 1GB+ exports.
#[tauri::command]
pub async fn export_container_to_file<R: Runtime>(
    app: AppHandle<R>,
    request: ExportToFileRequest,
) -> CmdResult<ExportToFileResult> {
    let api = cosmos_api(&app);
    use std::fs::File;
    use std::io::{BufWriter, Write};

    let start = Instant::now();
    let profile = store::get_connection(&app, &request.connection_id)?;

    // Get container info for partition key paths
    let container_settings = api
        .get_container(&profile, &request.database, &request.container)
        .await?;

    let partition_key_paths: Vec<String> = container_settings["partitionKey"]["paths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();

    // Create file and buffered writer (1MB buffer for large files)
    let file = File::create(&request.file_path)
        .map_err(|e| AppError::Cosmos(format!("Failed to create file: {}", e)))?;
    let mut writer = BufWriter::with_capacity(1024 * 1024, file);

    // Start JSON - documents array first (so we can count while streaming)
    write!(writer, "{{\"documents\":[").map_err(|e| AppError::Cosmos(e.to_string()))?;

    // Query and stream documents
    let query = "SELECT * FROM c";
    let mut pager = api
        .query_documents(&profile, &request.database, &request.container, query, None)
        .await?;

    let mut document_count: usize = 0;
    let mut first_doc = true;

    while let Some(page_result) = pager.next().await {
        let page = page_result?;

        for doc in page.items {
            if !first_doc {
                write!(writer, ",").map_err(|e| AppError::Cosmos(e.to_string()))?;
            }
            first_doc = false;

            serde_json::to_writer(&mut writer, &doc)
                .map_err(|e| AppError::Cosmos(e.to_string()))?;
            document_count += 1;

            // Flush periodically to keep memory usage low
            if document_count.is_multiple_of(5000) {
                writer
                    .flush()
                    .map_err(|e| AppError::Cosmos(e.to_string()))?;
            }
        }
    }

    // Write metadata AFTER documents (so count is accurate)
    let exported_at = Utc::now().to_rfc3339();
    write!(
        writer,
        r#"],"metadata":{{"database":"{}","container":"{}","partition_key_paths":{},"exported_at":"{}","document_count":{}}}}}"#,
        request.database.replace('"', "\\\""),
        request.container.replace('"', "\\\""),
        serde_json::to_string(&partition_key_paths).unwrap_or_else(|_| "[]".to_string()),
        exported_at,
        document_count
    ).map_err(|e| AppError::Cosmos(e.to_string()))?;

    writer
        .flush()
        .map_err(|e| AppError::Cosmos(e.to_string()))?;
    drop(writer);

    // Get final file size
    let file_size = std::fs::metadata(&request.file_path)
        .map(|m| m.len())
        .unwrap_or(0);

    Ok(ExportToFileResult {
        document_count,
        file_size_bytes: file_size,
        duration_ms: start.elapsed().as_millis(),
    })
}

/// Import documents from a file into a container.
/// For files under 500MB, loads into memory. For larger files,
/// uses memory-mapped I/O for better performance.
#[tauri::command]
pub async fn import_from_file<R: Runtime>(
    app: AppHandle<R>,
    request: ImportFromFileRequest,
) -> CmdResult<ImportResult> {
    use std::fs::File;
    use std::io::{BufReader, Read};

    let start = Instant::now();
    let profile = store::get_connection(&app, &request.connection_id)?;
    let api = cosmos_api(&app);

    // Read file with large buffer for efficiency
    let file = File::open(&request.file_path)
        .map_err(|e| AppError::Cosmos(format!("Failed to open file: {}", e)))?;
    let file_size = file.metadata().map(|m| m.len()).unwrap_or(0);

    // Use appropriately sized buffer based on file size
    let buffer_size = std::cmp::min(file_size as usize, 8 * 1024 * 1024); // Max 8MB buffer
    let mut reader = BufReader::with_capacity(buffer_size, file);

    let mut content = String::with_capacity(file_size as usize);
    reader
        .read_to_string(&mut content)
        .map_err(|e| AppError::Cosmos(format!("Failed to read file: {}", e)))?;

    // Parse JSON - the file format has documents array first now
    let export_data: serde_json::Value = serde_json::from_str(&content)
        .map_err(|e| AppError::Cosmos(format!("Invalid JSON: {}", e)))?;

    // Free the string memory
    drop(content);

    // Extract documents array
    let documents = export_data
        .get("documents")
        .and_then(|d| d.as_array())
        .ok_or_else(|| AppError::Cosmos("Missing 'documents' array in export file".to_string()))?;

    let mut imported_count = 0;
    let mut failed_count = 0;
    let mut errors: Vec<String> = Vec::new();
    let mut total_ru = 0.0;

    let metadata_pk_paths: Vec<String> = export_data
        .get("metadata")
        .and_then(|m| m.get("partition_key_paths"))
        .and_then(|p| p.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let partition_key_paths =
        resolve_partition_key_paths(&metadata_pk_paths, &request.partition_key_path);
    let total_docs = documents.len();

    emit_container_progress(
        &app,
        "import_from_file",
        "started",
        "Import from file started",
        ProgressTarget::new(
            &request.connection_id,
            &request.database,
            &request.container,
        ),
        Some(0),
        Some(total_docs),
    );

    let jobs = jobs(&app);
    let job = jobs::job_key(
        &request.connection_id,
        &request.database,
        &request.container,
    );
    jobs.begin(&job);
    let mut aborted = false;

    // Process documents
    for (idx, doc) in documents.iter().enumerate() {
        if jobs.is_cancelled(&job) {
            aborted = true;
            emit_container_progress(
                &app,
                "import_from_file",
                "cancelled",
                format!("Import stopped after {} of {}", idx, total_docs),
                ProgressTarget::new(
                    &request.connection_id,
                    &request.database,
                    &request.container,
                ),
                Some(idx),
                Some(total_docs),
            );
            break;
        }

        let pk = extract_partition_key_components(doc, &partition_key_paths);

        let doc_id = doc["id"].as_str().unwrap_or("unknown");
        match api
            .upsert_document(
                &profile,
                &request.database,
                &request.container,
                pk,
                doc_id,
                doc,
            )
            .await
        {
            Ok(request_charge) => {
                imported_count += 1;
                total_ru += request_charge.unwrap_or(0.0);
            }
            Err(e) => {
                failed_count += 1;
                if errors.len() < 10 {
                    errors.push(format!("Document {}: {}", doc_id, e));
                }
            }
        }

        if (idx + 1) % 250 == 0 || idx + 1 == total_docs {
            emit_container_progress(
                &app,
                "import_from_file",
                "in_progress",
                format!("Imported {} of {}", idx + 1, total_docs),
                ProgressTarget::new(
                    &request.connection_id,
                    &request.database,
                    &request.container,
                ),
                Some(idx + 1),
                Some(total_docs),
            );
        }
    }

    jobs.finish(&job);

    if errors.len() >= 10 {
        errors.push(format!("... and {} more errors", failed_count - 10));
    }

    let processed = imported_count + failed_count;
    emit_container_progress(
        &app,
        "import_from_file",
        if aborted { "cancelled" } else { "completed" },
        if aborted {
            format!(
                "Import cancelled: {} imported, {} failed, {} not attempted",
                imported_count,
                failed_count,
                total_docs - processed
            )
        } else {
            format!(
                "Import completed: {} succeeded, {} failed",
                imported_count, failed_count
            )
        },
        ProgressTarget::new(
            &request.connection_id,
            &request.database,
            &request.container,
        ),
        Some(processed),
        Some(total_docs),
    );

    Ok(ImportResult {
        imported_count,
        failed_count,
        errors,
        request_charge: total_ru,
        duration_ms: start.elapsed().as_millis(),
        aborted,
        backup_path: None,
    })
}

/// Validate and extract document ID for update/replace operations.
///
/// Returns the document ID string, or an error if:
/// - The document has no "id" field
/// - The "id" field is not a string
/// - The "id" field is empty
pub(crate) fn validate_document_id(doc: &serde_json::Value) -> Result<String, AppError> {
    let doc_id = doc["id"]
        .as_str()
        .ok_or_else(|| AppError::InvalidInput("Document must have an 'id' field".to_string()))?
        .to_string();

    if doc_id.is_empty() {
        return Err(AppError::InvalidInput(
            "Document 'id' cannot be empty".to_string(),
        ));
    }

    Ok(doc_id)
}

/// Extract partition key value from a document given the path.
pub(crate) fn extract_partition_key_value(doc: &serde_json::Value, path: &str) -> String {
    let parts: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let mut current = doc;

    for part in parts {
        if let Some(val) = current.get(part) {
            current = val;
        } else {
            return String::new();
        }
    }

    match current {
        serde_json::Value::String(s) => s.clone(),
        serde_json::Value::Number(n) => n.to_string(),
        serde_json::Value::Bool(b) => b.to_string(),
        _ => current.to_string(),
    }
}

pub(crate) fn extract_partition_key_components(
    doc: &serde_json::Value,
    paths: &[String],
) -> Vec<PartitionKeyValue> {
    let effective_paths: Vec<&str> = paths
        .iter()
        .map(|p| p.trim_start_matches('/'))
        .filter(|p| !p.is_empty())
        .collect();

    if effective_paths.is_empty() {
        return vec![PartitionKeyValue::from(extract_partition_key_value(
            doc, "",
        ))];
    }

    effective_paths
        .iter()
        .map(|path| {
            let value = extract_partition_key_value(doc, path);
            if value.is_empty() {
                PartitionKey::NULL
            } else if let Ok(json_value) = serde_json::from_str::<serde_json::Value>(&value) {
                match json_value {
                    serde_json::Value::Null => PartitionKey::NULL,
                    serde_json::Value::String(s) => PartitionKeyValue::from(s),
                    serde_json::Value::Number(n) => {
                        if let Some(i) = n.as_i64() {
                            PartitionKeyValue::from(i)
                        } else if let Some(u) = n.as_u64() {
                            PartitionKeyValue::from(u)
                        } else if let Some(f) = n.as_f64() {
                            // JSON has no NaN or infinity, so this cannot fail in practice.
                            PartitionKeyValue::try_from(f)
                                .unwrap_or_else(|_| PartitionKeyValue::from(value))
                        } else {
                            PartitionKeyValue::from(value)
                        }
                    }
                    serde_json::Value::Bool(b) => PartitionKeyValue::from(b.to_string()),
                    _ => PartitionKeyValue::from(value),
                }
            } else {
                PartitionKeyValue::from(value)
            }
        })
        .collect()
}

/// Get container settings.
#[tauri::command]
pub async fn get_container_settings<R: Runtime>(
    app: AppHandle<R>,
    ident: ContainerIdentifier,
) -> CmdResult<ContainerSettings> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &ident.connection_id)?;

    let container_json = api
        .get_container(&profile, &ident.database, &ident.container)
        .await?;

    Ok(ContainerSettings::from_container_json(
        ident.container,
        &container_json,
    ))
}

/// Change a container's time to live and geospatial type.
///
/// Reads the container first because Cosmos DB replaces a container wholesale;
/// the read supplies both the settings being preserved and the ETag that makes a
/// concurrent edit fail rather than be overwritten.
#[tauri::command]
pub async fn update_container_settings<R: Runtime>(
    app: AppHandle<R>,
    request: UpdateContainerSettingsRequest,
) -> CmdResult<ContainerSettings> {
    request.validate().map_err(AppError::InvalidInput)?;

    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &request.connection_id)?;

    let existing = api
        .get_container(&profile, &request.database, &request.container)
        .await?;

    let updated = api
        .replace_container_settings(
            &profile,
            &request.database,
            &request.container,
            &existing,
            request.default_ttl,
            request.geospatial_type,
        )
        .await?;

    Ok(ContainerSettings::from_container_json(
        request.container,
        &updated,
    ))
}

/// Get current indexing policy for a container.
#[tauri::command]
pub async fn get_container_indexing_policy<R: Runtime>(
    app: AppHandle<R>,
    ident: ContainerIdentifier,
) -> CmdResult<IndexingPolicySnapshot> {
    let api = cosmos_api(&app);
    let profile = store::get_connection(&app, &ident.connection_id)?;
    let container_json = api
        .get_container(&profile, &ident.database, &ident.container)
        .await?;

    let indexing_policy = container_json
        .get("indexingPolicy")
        .cloned()
        .unwrap_or_else(|| serde_json::json!({}));
    let etag = container_json
        .get("_etag")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string());

    Ok(IndexingPolicySnapshot {
        database: ident.database,
        container: ident.container,
        indexing_policy,
        etag,
    })
}

/// Apply a new indexing policy to a container.
#[tauri::command]
pub async fn apply_container_indexing_policy<R: Runtime>(
    app: AppHandle<R>,
    request: ApplyIndexingPolicyRequest,
) -> CmdResult<IndexingPolicySnapshot> {
    let api = cosmos_api(&app);
    if !request.indexing_policy.is_object() {
        return Err(AppError::InvalidInput(
            "indexing_policy must be a JSON object".to_string(),
        ));
    }

    let profile = store::get_connection(&app, &request.connection_id)?;
    let current_container_json = api
        .get_container(&profile, &request.database, &request.container)
        .await?;

    let updated = api
        .replace_container_indexing_policy(
            &profile,
            &request.database,
            &request.container,
            &current_container_json,
            &request.indexing_policy,
        )
        .await?;

    let indexing_policy = updated
        .get("indexingPolicy")
        .cloned()
        .unwrap_or_else(|| request.indexing_policy.clone());
    let etag = updated
        .get("_etag")
        .and_then(|value| value.as_str())
        .map(|value| value.to_string());

    Ok(IndexingPolicySnapshot {
        database: request.database,
        container: request.container,
        indexing_policy,
        etag,
    })
}

/// Where a container's documents are kept while it is recreated.
///
/// This is the app's data directory rather than the system's temporary one: once
/// the container is deleted this file is the only copy, and the system may clear
/// temporary files at any time.
fn recreate_backup_path<R: Runtime>(app: &AppHandle<R>, container: &str) -> CmdResult<PathBuf> {
    let failed = |e: String| AppError::Store(format!("Failed to prepare the backup folder: {e}"));
    let directory = app
        .path()
        .app_data_dir()
        .map_err(|e| failed(e.to_string()))?
        .join("backups");
    std::fs::create_dir_all(&directory).map_err(|e| failed(e.to_string()))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(&directory, std::fs::Permissions::from_mode(0o700))
            .map_err(|e| failed(e.to_string()))?;
    }

    let name: String = container
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "-_.".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    Ok(directory.join(format!(
        "{}-{}-{}.json",
        name,
        Utc::now().format("%Y%m%d-%H%M%S"),
        uuid::Uuid::new_v4()
    )))
}

/// Recreate a container, optionally restoring data.
///
/// The backup is removed only when the container was never touched, or when every
/// document in it was written back. In any other case it may be the last copy, so
/// it stays and the result or the error says where it is.
#[tauri::command]
pub async fn recreate_container<R: Runtime>(
    app: AppHandle<R>,
    request: RecreateContainerRequest,
) -> CmdResult<ImportResult> {
    let api = cosmos_api(&app);
    let connection_id = request.connection_id.clone();
    let database = request.database.clone();
    let container = request.container.clone();
    let profile = store::get_connection(&app, &request.connection_id)?;

    // 1. Get current container settings
    let container_json = api
        .get_container(&profile, &request.database, &request.container)
        .await?;

    let partition_key_paths: Vec<String> = container_json["partitionKey"]["paths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let default_ttl = container_json["defaultTtl"].as_i64().map(|v| v as i32);
    let indexing_policy = if container_json["indexingPolicy"].is_null() {
        None
    } else {
        Some(container_json["indexingPolicy"].clone())
    };
    let unique_key_policy = if container_json["uniqueKeyPolicy"].is_null() {
        None
    } else {
        Some(container_json["uniqueKeyPolicy"].clone())
    };
    let throughput = if let Some(container_rid) = container_json["_rid"].as_str() {
        api.get_container_throughput(&profile, container_rid)
            .await?
    } else {
        None
    };
    let backup_path = if request.restore_data {
        Some(recreate_backup_path(&app, &request.container)?)
    } else {
        None
    };
    let mut backed_up_count = 0;
    // Set before the delete is sent: a delete that reports an error, such as a
    // timeout, may still have gone through.
    let mut delete_attempted = false;

    let recreate_result: CmdResult<ImportResult> = async {
        if let Some(backup_path) = &backup_path {
            emit_container_progress(
                &app,
                "recreate_container",
                "backup_started",
                "Backing up container data",
                ProgressTarget::new(&connection_id, &database, &container),
                None,
                None,
            );
            let export_result = export_container_to_file(
                app.clone(),
                ExportToFileRequest {
                    connection_id: connection_id.clone(),
                    database: database.clone(),
                    container: container.clone(),
                    file_path: backup_path.to_string_lossy().to_string(),
                },
            )
            .await?;
            // The container is deleted next, so the backup has to be on the disk
            // itself and not only in the system's cache.
            std::fs::OpenOptions::new()
                .write(true)
                .open(backup_path)
                .and_then(|file| file.sync_all())
                .map_err(|e| AppError::Store(format!("Failed to save the backup: {e}")))?;
            backed_up_count = export_result.document_count;
            emit_container_progress(
                &app,
                "recreate_container",
                "backup_completed",
                format!(
                    "Backup completed ({} documents)",
                    export_result.document_count
                ),
                ProgressTarget::new(&connection_id, &database, &container),
                Some(export_result.document_count),
                Some(export_result.document_count),
            );
        }

        emit_container_progress(
            &app,
            "recreate_container",
            "delete_started",
            "Deleting existing container",
            ProgressTarget::new(&connection_id, &database, &container),
            None,
            None,
        );
        delete_attempted = true;
        api.delete_container(&profile, &request.database, &request.container)
            .await?;

        emit_container_progress(
            &app,
            "recreate_container",
            "create_started",
            "Creating container with preserved settings",
            ProgressTarget::new(&connection_id, &database, &container),
            None,
            None,
        );
        api.create_container(
            &profile,
            &request.database,
            &rest_api::ContainerDefinition {
                throughput: throughput.as_ref(),
                default_ttl,
                indexing_policy: indexing_policy.as_ref(),
                unique_key_policy: unique_key_policy.as_ref(),
                ..rest_api::ContainerDefinition::new(&request.container, &partition_key_paths)
            },
        )
        .await?;

        if let Some(backup_path) = &backup_path {
            emit_container_progress(
                &app,
                "recreate_container",
                "restore_started",
                "Restoring data from backup",
                ProgressTarget::new(&connection_id, &database, &container),
                None,
                None,
            );
            let import_result = import_from_file(
                app.clone(),
                ImportFromFileRequest {
                    connection_id: connection_id.clone(),
                    database: database.clone(),
                    container: container.clone(),
                    file_path: backup_path.to_string_lossy().to_string(),
                    partition_key_path: partition_key_paths
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "/id".to_string()),
                },
            )
            .await?;
            emit_container_progress(
                &app,
                "recreate_container",
                "completed",
                "Container recreation completed",
                ProgressTarget::new(&connection_id, &database, &container),
                Some(import_result.imported_count + import_result.failed_count),
                Some(import_result.imported_count + import_result.failed_count),
            );
            Ok(import_result)
        } else {
            emit_container_progress(
                &app,
                "recreate_container",
                "completed",
                "Container recreated without restoring data",
                ProgressTarget::new(&connection_id, &database, &container),
                Some(0),
                Some(0),
            );
            Ok(ImportResult {
                imported_count: 0,
                failed_count: 0,
                errors: Vec::new(),
                request_charge: 0.0,
                duration_ms: 0,
                aborted: false,
                backup_path: None,
            })
        }
    }
    .await;

    let Some(backup_path) = backup_path else {
        return recreate_result;
    };
    let fully_restored = matches!(
        &recreate_result,
        Ok(result) if !result.aborted
            && result.failed_count == 0
            && result.imported_count == backed_up_count
    );
    if fully_restored || !delete_attempted {
        let _ = std::fs::remove_file(&backup_path);
        return recreate_result;
    }

    let location = backup_path.to_string_lossy().to_string();
    match recreate_result {
        Ok(result) => Ok(ImportResult {
            backup_path: Some(location),
            ..result
        }),
        Err(err) => Err(err.with_note(&format!(
            "The container may be missing or incomplete. Its {backed_up_count} documents are \
             backed up in {location}. Create the container if it is missing, then use Import \
             Documents to restore them."
        ))),
    }
}

/// Duplicate a container, optionally copying data into the duplicate.
#[tauri::command]
pub async fn duplicate_container<R: Runtime>(
    app: AppHandle<R>,
    request: DuplicateContainerRequest,
) -> CmdResult<ImportResult> {
    let api = cosmos_api(&app);
    validate_duplicate_container_request(&request)?;

    let connection_id = request.connection_id.clone();
    let database = request.database.clone();
    let source_container = request.source_container.clone();
    let target_container = request.target_container.clone();
    let profile = store::get_connection(&app, &request.connection_id)?;

    let source_container_json = api
        .get_container(&profile, &request.database, &request.source_container)
        .await?;

    let partition_key_paths: Vec<String> = source_container_json["partitionKey"]["paths"]
        .as_array()
        .map(|arr| {
            arr.iter()
                .filter_map(|p| p.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    let default_ttl = source_container_json["defaultTtl"]
        .as_i64()
        .map(|v| v as i32);
    let indexing_policy = if source_container_json["indexingPolicy"].is_null() {
        None
    } else {
        Some(source_container_json["indexingPolicy"].clone())
    };
    let unique_key_policy = if source_container_json["uniqueKeyPolicy"].is_null() {
        None
    } else {
        Some(source_container_json["uniqueKeyPolicy"].clone())
    };
    let throughput = if let Some(container_rid) = source_container_json["_rid"].as_str() {
        api.get_container_throughput(&profile, container_rid)
            .await?
    } else {
        None
    };

    let temp_file_path = std::env::temp_dir().join(format!(
        "cosmonaut-duplicate-{}-to-{}-{}.json",
        request.source_container,
        request.target_container,
        uuid::Uuid::new_v4()
    ));
    let temp_file_path_str = temp_file_path.to_string_lossy().to_string();

    let duplicate_result: CmdResult<ImportResult> = async {
        if request.copy_data {
            emit_container_progress(
                &app,
                "duplicate_container",
                "backup_started",
                format!("Exporting source container '{}'", source_container),
                ProgressTarget::new(&connection_id, &database, &source_container),
                None,
                None,
            );
            let export_result = export_container_to_file(
                app.clone(),
                ExportToFileRequest {
                    connection_id: connection_id.clone(),
                    database: database.clone(),
                    container: source_container.clone(),
                    file_path: temp_file_path_str.clone(),
                },
            )
            .await?;
            emit_container_progress(
                &app,
                "duplicate_container",
                "backup_completed",
                format!(
                    "Source export completed ({} documents)",
                    export_result.document_count
                ),
                ProgressTarget::new(&connection_id, &database, &source_container),
                Some(export_result.document_count),
                Some(export_result.document_count),
            );
        }

        emit_container_progress(
            &app,
            "duplicate_container",
            "create_started",
            format!("Creating duplicate container '{}'", target_container),
            ProgressTarget::new(&connection_id, &database, &target_container),
            None,
            None,
        );
        api.create_container(
            &profile,
            &request.database,
            &rest_api::ContainerDefinition {
                throughput: throughput.as_ref(),
                default_ttl,
                indexing_policy: indexing_policy.as_ref(),
                unique_key_policy: unique_key_policy.as_ref(),
                ..rest_api::ContainerDefinition::new(
                    &request.target_container,
                    &partition_key_paths,
                )
            },
        )
        .await?;

        if request.copy_data {
            emit_container_progress(
                &app,
                "duplicate_container",
                "restore_started",
                format!("Importing data into '{}'", target_container),
                ProgressTarget::new(&connection_id, &database, &target_container),
                None,
                None,
            );
            let import_result = import_from_file(
                app.clone(),
                ImportFromFileRequest {
                    connection_id: connection_id.clone(),
                    database: database.clone(),
                    container: target_container.clone(),
                    file_path: temp_file_path_str.clone(),
                    partition_key_path: partition_key_paths
                        .first()
                        .cloned()
                        .unwrap_or_else(|| "/id".to_string()),
                },
            )
            .await?;
            emit_container_progress(
                &app,
                "duplicate_container",
                "completed",
                format!("Container '{}' duplicated successfully", target_container),
                ProgressTarget::new(&connection_id, &database, &target_container),
                Some(import_result.imported_count + import_result.failed_count),
                Some(import_result.imported_count + import_result.failed_count),
            );
            Ok(import_result)
        } else {
            emit_container_progress(
                &app,
                "duplicate_container",
                "completed",
                format!("Container '{}' created without data copy", target_container),
                ProgressTarget::new(&connection_id, &database, &target_container),
                Some(0),
                Some(0),
            );
            Ok(ImportResult {
                imported_count: 0,
                failed_count: 0,
                errors: Vec::new(),
                request_charge: 0.0,
                duration_ms: 0,
                aborted: false,
                backup_path: None,
            })
        }
    }
    .await;

    if request.copy_data {
        let _ = std::fs::remove_file(&temp_file_path);
    }

    duplicate_result
}

/// The managed AI provider, swapped for a scripted one in tests.
fn ai_provider<R: Runtime>(app: &AppHandle<R>) -> SharedAiProvider {
    app.state::<SharedAiProvider>().inner().clone()
}

/// The saved AI Query settings, without the API key.
#[tauri::command]
pub async fn get_ai_settings<R: Runtime>(app: AppHandle<R>) -> CmdResult<Option<AiSettingsInfo>> {
    Ok(ai_settings::load(&app)?.as_ref().map(AiSettingsInfo::from))
}

#[tauri::command]
pub async fn save_ai_settings<R: Runtime>(
    app: AppHandle<R>,
    request: SaveAiSettingsRequest,
) -> CmdResult<AiSettingsInfo> {
    let existing = ai_settings::load(&app)?;
    let settings = request.into_settings(existing.as_ref())?;
    ai_settings::save(&app, &settings)?;
    Ok(AiSettingsInfo::from(&settings))
}

#[tauri::command]
pub async fn delete_ai_settings<R: Runtime>(app: AppHandle<R>) -> CmdResult<()> {
    ai_settings::delete(&app)
}

/// Writes a query for a plain-language request on one container.
#[tauri::command]
pub async fn generate_ai_query<R: Runtime>(
    app: AppHandle<R>,
    request: AiQueryRequest,
) -> CmdResult<AiQueryResult> {
    let settings = ai_settings::load(&app)?.ok_or_else(|| {
        AppError::InvalidInput("Set up an AI provider in AI Query settings first.".to_string())
    })?;
    let profile = store::get_connection(&app, &request.connection_id)?;
    let api = cosmos_api(&app);
    let provider = ai_provider(&app);
    ai_query::generate(
        &api,
        provider.as_ref(),
        &profile,
        &settings,
        &request,
        Utc::now(),
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::cosmos_api::QueryPage;
    use crate::fake_cosmos_api::FakeCosmosApi;
    use azure_core::http::headers::{AsHeaders, HeaderName};
    use serde_json::json;
    use std::sync::Arc;
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};

    /// A mock Tauri app with the fake data plane and a saved connection.
    ///
    /// Commands are invoked as plain async functions against this handle, so
    /// the whole body runs — validation, orchestration and error mapping —
    /// with only the network faked out.
    fn app_with(api: FakeCosmosApi) -> (tauri::App<MockRuntime>, FakeCosmosApi) {
        // The store plugin derives its path from the app identifier, so each
        // test gets a unique one. Without this, tests running in parallel share
        // one connections.json and see each other's writes.
        let mut context = mock_context(noop_assets());
        context.config_mut().identifier = format!("com.cosmonaut.test.{}", uuid::Uuid::new_v4());

        let app = mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .expect("failed to create mock tauri app");

        // Registered exactly as the app registers them, so a mismatch between
        // the two cannot hide behind the harness.
        crate::cosmos_api::manage_cosmos_state(
            &app,
            Arc::new(CosmosClientCache::new()),
            Arc::new(api.clone()),
        );

        crate::store::save_connection(app.handle(), test_connection_profile())
            .expect("seed connection");

        (app, api)
    }

    fn test_connection_profile() -> ConnectionProfile {
        ConnectionProfile {
            id: "conn-1".to_string(),
            name: "Test".to_string(),
            endpoint: "https://acct.documents.azure.com:443/".to_string(),
            key: "dGVzdC1rZXk=".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    /// Container JSON shaped like a real Cosmos container read.
    fn container_json(id: &str, partition_key_paths: &[&str]) -> serde_json::Value {
        json!({
            "id": id,
            "_rid": format!("rid-{}", id),
            "partitionKey": { "paths": partition_key_paths, "kind": "Hash" },
            "indexingPolicy": {
                "indexingMode": "consistent",
                "automatic": true,
                "includedPaths": [{ "path": "/*" }],
                "excludedPaths": []
            }
        })
    }

    fn partition_components_to_header(components: Vec<PartitionKeyValue>) -> String {
        let headers = PartitionKey::try_from(components)
            .expect("valid partition key")
            .as_headers()
            .expect("partition key headers");
        let (name, value) = headers.into_iter().next().expect("partition key header");
        assert_eq!(
            name,
            HeaderName::from_static("x-ms-documentdb-partitionkey")
        );
        value.as_str().to_string()
    }

    #[test]
    fn test_normalize_metric_key_strips_non_alphanumerics() {
        assert_eq!(
            normalize_metric_key("Retrieved Document Count"),
            "retrieveddocumentcount"
        );
        assert_eq!(normalize_metric_key("index-Lookup_Time"), "indexlookuptime");
        assert_eq!(normalize_metric_key(""), "");
    }

    #[test]
    fn test_usage_timespan_passes_through_iso8601_durations() {
        for value in ["PT1H", "PT6H", "PT24H", "P1D", "P7D"] {
            assert_eq!(usage_timespan(value).expect("supported duration"), value);
        }
        assert_eq!(usage_timespan("  PT1H  ").expect("trimmed"), "PT1H");
    }

    #[test]
    fn test_usage_timespan_normalizes_explicit_ranges() {
        let range = "2026-01-01T00:00:00+00:00/2026-01-02T00:00:00+00:00";
        assert_eq!(
            usage_timespan(range).expect("explicit range"),
            "2026-01-01T00:00:00Z/2026-01-02T00:00:00Z"
        );
    }

    #[test]
    fn test_usage_timespan_expands_shorthand_windows() {
        for value in ["1h", "6h", "24h", "7d"] {
            let expanded = usage_timespan(value).expect("shorthand window");
            let (start, end) = expanded.split_once('/').expect("start/end pair");
            assert!(start.ends_with('Z'), "start not RFC3339 UTC: {start}");
            assert!(end.ends_with('Z'), "end not RFC3339 UTC: {end}");
            assert!(start < end, "start must precede end: {expanded}");
        }
    }

    #[test]
    fn test_usage_timespan_rejects_unknown_values() {
        let err = usage_timespan("yesterday").expect_err("unsupported timespan");
        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[test]
    fn test_escape_monitor_filter_value_doubles_single_quotes() {
        assert_eq!(escape_monitor_filter_value("plain"), "plain");
        assert_eq!(escape_monitor_filter_value("o'brien"), "o''brien");
    }

    #[test]
    fn test_usage_filter_combinations() {
        assert_eq!(usage_filter(None, None), None);
        assert_eq!(
            usage_filter(Some("db"), None),
            Some("DatabaseName eq 'db'".to_string())
        );
        assert_eq!(
            usage_filter(None, Some("coll")),
            Some("CollectionName eq 'coll'".to_string())
        );
        assert_eq!(
            usage_filter(Some("db"), Some("coll")),
            Some("DatabaseName eq 'db' and CollectionName eq 'coll'".to_string())
        );
    }

    #[test]
    fn test_usage_filter_ignores_blank_values_and_escapes_quotes() {
        assert_eq!(usage_filter(Some("   "), Some("")), None);
        assert_eq!(
            usage_filter(Some("o'db"), None),
            Some("DatabaseName eq 'o''db'".to_string())
        );
    }

    #[test]
    fn test_default_usage_metrics_covers_expected_counters() {
        let metrics = default_usage_metrics();
        assert!(metrics.contains(&"TotalRequestUnits".to_string()));
        assert!(metrics.contains(&"NormalizedRUConsumption".to_string()));
        assert!(metrics.contains(&"DataUsage".to_string()));
    }

    #[test]
    fn test_dimension_value_lookup_is_case_insensitive() {
        let metadata = json!([
            { "name": { "value": "DatabaseName" }, "value": "orders" },
            { "name": { "value": "collectionname" }, "value": "line-items" }
        ]);

        assert_eq!(
            dimension_value(&metadata, "databasename"),
            Some("orders".to_string())
        );
        assert_eq!(
            dimension_value(&metadata, "CollectionName"),
            Some("line-items".to_string())
        );
        assert_eq!(dimension_value(&metadata, "Region"), None);
        assert_eq!(dimension_value(&json!({}), "DatabaseName"), None);
    }

    #[test]
    fn test_number_field_reads_only_numeric_values() {
        let datum = json!({ "total": 12.5, "count": 3, "label": "n/a" });
        assert_eq!(number_field(&datum, "total"), Some(12.5));
        assert_eq!(number_field(&datum, "count"), Some(3.0));
        assert_eq!(number_field(&datum, "label"), None);
        assert_eq!(number_field(&datum, "missing"), None);
    }

    #[test]
    fn test_flatten_usage_metrics_extracts_points_with_dimensions() {
        let response = json!({
            "value": [{
                "name": { "value": "TotalRequestUnits" },
                "unit": "Count",
                "timeseries": [{
                    "metadatavalues": [
                        { "name": { "value": "DatabaseName" }, "value": "orders" },
                        { "name": { "value": "CollectionName" }, "value": "items" }
                    ],
                    "data": [
                        { "timeStamp": "2026-01-01T00:00:00Z", "total": 10.0, "average": 5.0 },
                        { "timeStamp": "2026-01-01T00:05:00Z", "maximum": 7.0 }
                    ]
                }]
            }]
        });

        let points = flatten_usage_metrics(&response, None, None);
        assert_eq!(points.len(), 2);
        assert_eq!(points[0].metric, "TotalRequestUnits");
        assert_eq!(points[0].unit, Some("Count".to_string()));
        assert_eq!(points[0].total, Some(10.0));
        assert_eq!(points[0].database, Some("orders".to_string()));
        assert_eq!(points[0].container, Some("items".to_string()));
        assert_eq!(points[1].maximum, Some(7.0));
        assert_eq!(points[1].total, None);
    }

    #[test]
    fn test_flatten_usage_metrics_uses_fallback_dimensions_and_skips_empty_data() {
        let response = json!({
            "value": [{
                "name": { "localizedValue": "Data Usage" },
                "timeseries": [{
                    "metadatavalues": [],
                    "data": [
                        { "timeStamp": "2026-01-01T00:00:00Z" },
                        { "timeStamp": "2026-01-01T00:05:00Z", "count": 2.0 },
                        { "total": 99.0 }
                    ]
                }]
            }]
        });

        let points = flatten_usage_metrics(&response, Some("fallback-db"), Some("fallback-coll"));
        // Datum 1 has no numeric aggregate and datum 3 has no timestamp; both are dropped.
        assert_eq!(points.len(), 1);
        assert_eq!(points[0].metric, "Data Usage");
        assert_eq!(points[0].count, Some(2.0));
        assert_eq!(points[0].database, Some("fallback-db".to_string()));
        assert_eq!(points[0].container, Some("fallback-coll".to_string()));
    }

    #[test]
    fn test_flatten_usage_metrics_tolerates_missing_sections() {
        assert!(flatten_usage_metrics(&json!({}), None, None).is_empty());
        assert!(flatten_usage_metrics(&json!({ "value": [] }), None, None).is_empty());
        assert!(flatten_usage_metrics(
            &json!({ "value": [{ "name": { "value": "M" } }] }),
            None,
            None
        )
        .is_empty());
    }

    #[test]
    fn test_sanitize_decryption_profile_accepts_valid_azure_cli_profile() {
        let sanitized = sanitize_decryption_profile(Some(ConnectionDecryptionProfile {
            auth_method: "  azureCli  ".to_string(),
            key_vault_key_id: "  https://vault.vault.azure.net/keys/app-key  ".to_string(),
        }))
        .expect("valid profile")
        .expect("profile retained");

        assert_eq!(sanitized.auth_method, "azureCli");
        assert_eq!(
            sanitized.key_vault_key_id,
            "https://vault.vault.azure.net/keys/app-key"
        );
    }

    #[test]
    fn test_sanitize_decryption_profile_treats_blank_as_absent() {
        assert!(sanitize_decryption_profile(None)
            .expect("none is valid")
            .is_none());
        assert!(
            sanitize_decryption_profile(Some(ConnectionDecryptionProfile {
                auth_method: "   ".to_string(),
                key_vault_key_id: "  ".to_string(),
            }))
            .expect("blank is valid")
            .is_none()
        );
    }

    #[test]
    fn test_sanitize_decryption_profile_rejects_invalid_input() {
        let cases = [
            // Unsupported auth method.
            ("managedIdentity", "https://vault.vault.azure.net/keys/k"),
            // Auth method set but key missing.
            ("azureCli", ""),
            // Key is not a full Key Vault key URI.
            ("azureCli", "vault.azure.net/keys/k"),
            ("azureCli", "https://vault.vault.azure.net/secrets/k"),
        ];

        for (auth_method, key_vault_key_id) in cases {
            let err = sanitize_decryption_profile(Some(ConnectionDecryptionProfile {
                auth_method: auth_method.to_string(),
                key_vault_key_id: key_vault_key_id.to_string(),
            }))
            .expect_err("profile must be rejected");
            assert!(
                matches!(err, AppError::InvalidInput(_)),
                "expected InvalidInput for ({auth_method}, {key_vault_key_id})"
            );
        }
    }

    #[test]
    fn test_azure_resource_from_account_maps_all_fields() {
        let account = AzureCliCosmosAccount {
            id: "/subscriptions/sub-1/resourceGroups/rg/providers/Microsoft.DocumentDB/databaseAccounts/acct".to_string(),
            name: "acct".to_string(),
            resource_group: "rg".to_string(),
            endpoint: "https://acct.documents.azure.com:443/".to_string(),
            subscription_id: Some("sub-1".to_string()),
        };

        let resource = azure_resource_from_account(&account);
        assert_eq!(resource.id, account.id);
        assert_eq!(resource.account_name, "acct");
        assert_eq!(resource.resource_group, "rg");
        assert_eq!(resource.subscription_id, Some("sub-1".to_string()));
    }

    #[test]
    fn test_partition_key_paths_from_container_reads_policy() {
        let container = json!({ "partitionKey": { "paths": ["/tenantId", "/userId"] } });
        assert_eq!(
            partition_key_paths_from_container(&container),
            vec!["/tenantId".to_string(), "/userId".to_string()]
        );
        assert!(partition_key_paths_from_container(&json!({})).is_empty());
        // Non-string entries are skipped rather than panicking.
        assert!(partition_key_paths_from_container(
            &json!({ "partitionKey": { "paths": [1, 2] } })
        )
        .is_empty());
    }

    #[test]
    fn test_indexing_path_and_unique_key_counts() {
        let container = json!({
            "indexingPolicy": {
                "includedPaths": [{ "path": "/*" }, { "path": "/a/?" }],
                "excludedPaths": [{ "path": "/b/*" }]
            },
            "uniqueKeyPolicy": {
                "uniqueKeys": [{ "paths": ["/email"] }]
            }
        });

        assert_eq!(indexing_path_count(&container, "includedPaths"), 2);
        assert_eq!(indexing_path_count(&container, "excludedPaths"), 1);
        assert_eq!(unique_key_count(&container), 1);

        assert_eq!(indexing_path_count(&json!({}), "includedPaths"), 0);
        assert_eq!(unique_key_count(&json!({})), 0);
    }

    #[test]
    fn test_max_items_constants() {
        assert_eq!(DEFAULT_MAX_ITEMS, 100);
        assert_eq!(MAX_ITEMS_LIMIT, 10000);
    }

    #[test]
    fn test_parse_partition_query_metrics_basic_pairs() {
        let parsed = parse_partition_query_metrics(
            "retrievedDocumentCount=17;outputDocumentCount=17;indexLookupTimeInMs=0.01",
        );

        assert_eq!(parsed.get("retrieveddocumentcount"), Some(&17.0));
        assert_eq!(parsed.get("outputdocumentcount"), Some(&17.0));
        assert_eq!(parsed.get("indexlookuptimeinms"), Some(&0.01));
    }

    #[test]
    fn test_parse_partition_query_metrics_partition_prefixed() {
        let parsed = parse_partition_query_metrics(
            "0=retrievedDocumentCount=12;outputDocumentCount=11;vmExecutionTimeInMs=0.2",
        );

        assert_eq!(parsed.get("retrieveddocumentcount"), Some(&12.0));
        assert_eq!(parsed.get("outputdocumentcount"), Some(&11.0));
        assert_eq!(parsed.get("vmexecutiontimeinms"), Some(&0.2));
    }

    #[test]
    fn test_apply_query_metrics_header_aggregates_multi_partition() {
        let mut stats = QueryStats::default();
        apply_query_metrics_header(
            &mut stats,
            concat!(
                "0=retrievedDocumentCount=10;outputDocumentCount=8;",
                "retrievedDocumentSize=1000;outputDocumentSize=700;",
                "indexLookupTimeInMs=0.10;documentLoadTimeInMs=0.20;",
                "runtimeExecutionTimeInMs=0.30;systemFunctionExecutionTimeInMs=0.00;",
                "userDefinedFunctionExecutionTimeInMs=0.00;documentWriteTimeInMs=0.01;indexHitRatio=1.0,",
                "1=retrievedDocumentCount=7;outputDocumentCount=7;",
                "retrievedDocumentSize=588;outputDocumentSize=708;",
                "indexLookupTimeInMs=0.00;documentLoadTimeInMs=0.06;",
                "runtimeExecutionTimeInMs=0.01;systemFunctionExecutionTimeInMs=0.00;",
                "userDefinedFunctionExecutionTimeInMs=0.00;documentWriteTimeInMs=0.07;indexHitRatio=1.0"
            ),
        );

        assert_eq!(stats.retrieved_document_count, 17);
        assert_eq!(stats.output_document_count, 15);
        assert_eq!(stats.retrieved_document_size, 1588);
        assert_eq!(stats.output_document_size, 1408);
        assert_eq!(stats.index_hit_document_count, 17);
        assert!((stats.index_lookup_time_ms - 0.10).abs() < 0.0001);
        assert!((stats.document_load_time_ms - 0.26).abs() < 0.0001);
        assert!((stats.query_engine_execution_time_ms - 0.31).abs() < 0.0001);
        assert!((stats.document_write_time_ms - 0.08).abs() < 0.0001);
    }

    #[test]
    fn test_apply_query_metrics_header_uses_vm_time_fallback() {
        let mut stats = QueryStats::default();
        apply_query_metrics_header(
            &mut stats,
            "retrievedDocumentCount=1;outputDocumentCount=1;vmExecutionTimeInMs=0.42",
        );

        assert!((stats.query_engine_execution_time_ms - 0.42).abs() < 0.0001);
    }

    #[test]
    fn test_estimate_documents_size_bytes_matches_serialized_sum() {
        let documents = vec![
            json!({"id":"1","name":"Alice","tags":["a","b"]}),
            json!({"id":"2","active":true,"score":42}),
        ];

        let expected: u64 = documents
            .iter()
            .map(|doc| serde_json::to_vec(doc).unwrap().len() as u64)
            .sum();

        let actual = estimate_documents_size_bytes(&documents);
        assert_eq!(actual, expected);
        assert!(actual > 0);
    }

    #[test]
    fn test_query_result_creation() {
        let documents = vec![
            json!({"id": "1", "name": "test1"}),
            json!({"id": "2", "name": "test2"}),
        ];

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge: 2.95,
            duration_ms: 150,
            ru_per_sec: 2.95 / 0.15,

            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 2);
        assert_eq!(result.documents.len(), 2);
        assert!((result.request_charge - 2.95).abs() < 0.01);
        assert_eq!(result.duration_ms, 150);
        assert!((result.ru_per_sec - 19.67).abs() < 0.01);
    }

    #[test]
    fn test_query_result_zero_duration() {
        let result = QueryResult {
            documents: vec![],
            count: 0,
            request_charge: 5.0,
            duration_ms: 0,
            ru_per_sec: 0.0,

            query_stats: QueryStats::default(),
        };

        assert_eq!(result.ru_per_sec, 0.0);
    }

    #[test]
    fn test_query_result_ru_per_sec_calculation() {
        // Test 1: 10 RU in 1 second
        let charge = 10.0;
        let duration_ms = 1000;
        let expected_ru_per_sec = charge / (duration_ms as f64 / 1000.0);
        assert!((expected_ru_per_sec - 10.0).abs() < 0.01);

        // Test 2: 5 RU in 500ms
        let charge = 5.0;
        let duration_ms = 500;
        let expected_ru_per_sec = charge / (duration_ms as f64 / 1000.0);
        assert!((expected_ru_per_sec - 10.0).abs() < 0.01);

        // Test 3: 2.5 RU in 100ms
        let charge = 2.5;
        let duration_ms = 100;
        let expected_ru_per_sec = charge / (duration_ms as f64 / 1000.0);
        assert!((expected_ru_per_sec - 25.0).abs() < 0.01);
    }

    #[test]
    fn test_query_request_creation() {
        let request = QueryRequest {
            connection_id: "test-conn".to_string(),
            database: "test-db".to_string(),
            container: "test-container".to_string(),
            query: "SELECT * FROM c".to_string(),
            partition_key_value: Some("pk1".to_string()),
            max_items: Some(100),
        };

        assert_eq!(request.connection_id, "test-conn");
        assert_eq!(request.database, "test-db");
        assert_eq!(request.container, "test-container");
        assert_eq!(request.query, "SELECT * FROM c");
        assert_eq!(request.partition_key_value, Some("pk1".to_string()));
        assert_eq!(request.max_items, Some(100));
    }

    #[test]
    fn test_query_request_defaults() {
        let request = QueryRequest {
            connection_id: "test-conn".to_string(),
            database: "test-db".to_string(),
            container: "test-container".to_string(),
            query: "SELECT * FROM c".to_string(),
            partition_key_value: None,
            max_items: None,
        };

        assert_eq!(request.partition_key_value, None);
        assert_eq!(request.max_items, None);
    }

    #[test]
    fn test_query_result_serialization() {
        let result = QueryResult {
            documents: vec![json!({"id": "1"})],
            count: 1,
            request_charge: 3.25,
            duration_ms: 250,
            ru_per_sec: 12.56,

            query_stats: QueryStats::default(),
        };

        let serialized = serde_json::to_string(&result).unwrap();
        let deserialized: QueryResult = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.count, result.count);
        assert!((deserialized.request_charge - result.request_charge).abs() < 0.01);
        assert_eq!(deserialized.duration_ms, result.duration_ms);
        assert!((deserialized.ru_per_sec - result.ru_per_sec).abs() < 0.01);
    }

    #[test]
    fn test_document_identifier_creation() {
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "db-1".to_string(),
            container: "container-1".to_string(),
            document_id: "doc-1".to_string(),
            partition_key_value: "pk-1".to_string(),
        };

        assert_eq!(ident.connection_id, "conn-1");
        assert_eq!(ident.database, "db-1");
        assert_eq!(ident.container, "container-1");
        assert_eq!(ident.document_id, "doc-1");
        assert_eq!(ident.partition_key_value, "pk-1");
    }

    /// A profile with the given auth mode and optional Azure resource.
    fn rbac_test_profile(
        auth_mode: AuthMode,
        azure_resource: Option<CosmosAzureResource>,
    ) -> ConnectionProfile {
        ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test Connection".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: String::new(),
            auth_mode,
            decryption_profile: None,
            azure_resource,
        }
    }

    fn azure_resource(account_name: &str) -> CosmosAzureResource {
        CosmosAzureResource {
            id: format!(
                "/subscriptions/sub/resourceGroups/rg/providers/Microsoft.DocumentDB/databaseAccounts/{}",
                account_name
            ),
            account_name: account_name.to_string(),
            resource_group: "rg".to_string(),
            subscription_id: Some("sub".to_string()),
        }
    }

    #[test]
    fn test_rbac_denial_explains_a_403_on_an_entra_id_connection() {
        let profile = rbac_test_profile(AuthMode::EntraId, Some(azure_resource("my-account")));
        let error = AppError::Cosmos("403: Forbidden".to_string());

        let explained = explain_rbac_denial(&profile, error);

        let message = explained.to_string();
        // The account name lets the user paste the fix command as-is.
        assert!(message.contains("my-account"));
        assert!(message.contains("data-plane role"));
        assert!(message.contains("az cosmosdb sql role assignment create"));
        // The original error is retained for diagnosis.
        assert!(message.contains("403: Forbidden"));
        assert!(matches!(explained, AppError::Connection(_)));
    }

    #[test]
    fn test_rbac_denial_falls_back_when_the_azure_resource_is_unknown() {
        // Manually entered connections have no Azure resource metadata.
        let profile = rbac_test_profile(AuthMode::EntraId, None);
        let error = AppError::Cosmos("403: Forbidden".to_string());

        let explained = explain_rbac_denial(&profile, error);

        assert!(explained.to_string().contains("<account>"));
    }

    #[test]
    fn test_rbac_denial_leaves_key_auth_errors_untouched() {
        // A 403 under key auth means a bad key, not a missing role assignment.
        let profile = rbac_test_profile(AuthMode::Key, Some(azure_resource("my-account")));
        let error = AppError::Cosmos("403: Forbidden".to_string());

        let explained = explain_rbac_denial(&profile, error);

        assert!(matches!(explained, AppError::Cosmos(_)));
        assert_eq!(explained.to_string(), "Cosmos DB error: 403: Forbidden");
    }

    #[test]
    fn test_rbac_denial_leaves_non_403_errors_untouched() {
        let profile = rbac_test_profile(AuthMode::EntraId, Some(azure_resource("my-account")));

        for original in [
            AppError::Cosmos("404: NotFound".to_string()),
            AppError::Cosmos("401: Unauthorized".to_string()),
            AppError::Connection("dns failure".to_string()),
        ] {
            let text = original.to_string();
            let explained = explain_rbac_denial(&profile, original);
            assert_eq!(
                explained.to_string(),
                text,
                "only a 403 should be rewritten"
            );
        }
    }

    #[test]
    fn test_connection_info_from_profile() {
        let profile = ConnectionProfile {
            id: "test-id".to_string(),
            name: "Test Connection".to_string(),
            endpoint: "https://test.documents.azure.com:443/".to_string(),
            key: "secret-key".to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        };

        let info = ConnectionInfo::from(&profile);

        assert_eq!(info.id, profile.id);
        assert_eq!(info.name, profile.name);
        assert_eq!(info.endpoint, profile.endpoint);
    }

    #[test]
    fn test_database_info_creation() {
        let db = DatabaseInfo {
            id: "test-database".to_string(),
        };

        assert_eq!(db.id, "test-database");
    }

    #[test]
    fn test_container_info_creation() {
        let container = ContainerInfo {
            id: "test-container".to_string(),
            partition_key_paths: vec!["/partitionKey".to_string(), "/id".to_string()],
            client_encryption_policy: None,
        };

        assert_eq!(container.id, "test-container");
        assert_eq!(container.partition_key_paths.len(), 2);
        assert_eq!(container.partition_key_paths[0], "/partitionKey");
    }

    #[test]
    fn test_query_result_statistics_accuracy() {
        // Test realistic Cosmos DB scenario
        let documents = vec![
            json!({"id": "1", "name": "Alice", "age": 30}),
            json!({"id": "2", "name": "Bob", "age": 25}),
            json!({"id": "3", "name": "Charlie", "age": 35}),
        ];

        // Simulate a query that took 245ms and cost 4.23 RUs
        let duration_ms = 245_u128;
        let request_charge = 4.23;
        let ru_per_sec = if duration_ms > 0 {
            request_charge / (duration_ms as f64 / 1000.0)
        } else {
            0.0
        };

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge,
            duration_ms,
            ru_per_sec,
            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 3);
        assert_eq!(result.documents.len(), 3);
        assert!((result.request_charge - 4.23).abs() < 0.001);
        assert_eq!(result.duration_ms, 245);
        // Expected: 4.23 / 0.245 = ~17.27 RU/s
        assert!((result.ru_per_sec - 17.27).abs() < 0.01);
    }

    #[test]
    fn test_query_result_empty_results() {
        let result = QueryResult {
            documents: vec![],
            count: 0,
            request_charge: 2.83,
            duration_ms: 50,
            ru_per_sec: 56.6,

            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 0);
        assert!(result.documents.is_empty());
        assert!(result.request_charge > 0.0); // Even empty queries cost RUs
    }

    #[test]
    fn test_query_result_large_dataset() {
        // Simulate a query with max_items limit
        let documents: Vec<serde_json::Value> = (0..100)
            .map(|i| json!({"id": i.to_string(), "value": i * 2}))
            .collect();

        let result = QueryResult {
            documents: documents.clone(),
            count: documents.len(),
            request_charge: 15.67,
            duration_ms: 890,
            ru_per_sec: 17.61,

            query_stats: QueryStats::default(),
        };

        assert_eq!(result.count, 100);
        assert_eq!(result.documents.len(), 100);
    }

    #[test]
    fn test_query_result_high_ru_consumption() {
        // Test high RU scenario (cross-partition query)
        let result = QueryResult {
            documents: vec![json!({"id": "1"})],
            count: 1,
            request_charge: 125.45,
            duration_ms: 3500,
            ru_per_sec: 35.84,

            query_stats: QueryStats::default(),
        };

        assert!(result.request_charge > 100.0);
        assert!(result.duration_ms > 1000);
    }

    #[test]
    fn test_saved_query_creation() {
        let query = SavedQuery {
            id: "query-1".to_string(),
            name: "Get All Users".to_string(),
            query: "SELECT * FROM c WHERE c.type = 'user'".to_string(),
            connection_id: "conn-1".to_string(),
            database: Some("mydb".to_string()),
            container: Some("users".to_string()),
            created_at: "2026-02-07T12:00:00Z".to_string(),
        };

        assert_eq!(query.id, "query-1");
        assert_eq!(query.name, "Get All Users");
        assert!(query.database.is_some());
        assert!(query.container.is_some());
    }

    #[test]
    fn test_saved_query_global_scope() {
        let query = SavedQuery {
            id: "query-2".to_string(),
            name: "Global Query".to_string(),
            query: "SELECT VALUE COUNT(1) FROM c".to_string(),
            connection_id: "conn-1".to_string(),
            database: None,
            container: None,
            created_at: "2026-02-07T12:00:00Z".to_string(),
        };

        assert!(query.database.is_none());
        assert!(query.container.is_none());
    }

    // ==================== Import/Export Tests ====================

    #[test]
    fn test_extract_partition_key_simple_path() {
        let doc = json!({
            "id": "doc-1",
            "partitionKey": "pk-value-123",
            "name": "Test Document"
        });

        let pk = extract_partition_key_value(&doc, "partitionKey");
        assert_eq!(pk, "pk-value-123");
    }

    #[test]
    fn test_extract_partition_key_with_leading_slash() {
        let doc = json!({
            "id": "doc-1",
            "pk": "my-partition"
        });

        let pk = extract_partition_key_value(&doc, "/pk");
        assert_eq!(pk, "my-partition");
    }

    #[test]
    fn test_extract_partition_key_nested_path() {
        let doc = json!({
            "id": "doc-1",
            "metadata": {
                "category": "electronics",
                "region": "us-west"
            }
        });

        let pk = extract_partition_key_value(&doc, "/metadata/category");
        assert_eq!(pk, "electronics");
    }

    #[test]
    fn test_extract_partition_key_deeply_nested() {
        let doc = json!({
            "id": "doc-1",
            "level1": {
                "level2": {
                    "level3": {
                        "value": "deep-value"
                    }
                }
            }
        });

        let pk = extract_partition_key_value(&doc, "/level1/level2/level3/value");
        assert_eq!(pk, "deep-value");
    }

    #[test]
    fn test_extract_partition_key_numeric_value() {
        let doc = json!({
            "id": "doc-1",
            "userId": 42
        });

        let pk = extract_partition_key_value(&doc, "userId");
        assert_eq!(pk, "42");
    }

    #[test]
    fn test_extract_partition_key_boolean_value() {
        let doc = json!({
            "id": "doc-1",
            "isActive": true
        });

        let pk = extract_partition_key_value(&doc, "isActive");
        assert_eq!(pk, "true");
    }

    #[test]
    fn test_extract_partition_key_missing_field() {
        let doc = json!({
            "id": "doc-1",
            "name": "Test"
        });

        let pk = extract_partition_key_value(&doc, "nonexistent");
        assert_eq!(pk, "");
    }

    #[test]
    fn test_extract_partition_key_missing_nested_field() {
        let doc = json!({
            "id": "doc-1",
            "data": {
                "foo": "bar"
            }
        });

        let pk = extract_partition_key_value(&doc, "/data/missing/path");
        assert_eq!(pk, "");
    }

    #[test]
    fn test_extract_partition_key_empty_path() {
        let doc = json!({
            "id": "doc-1"
        });

        let pk = extract_partition_key_value(&doc, "");
        // Empty path returns the whole document as string
        assert!(pk.contains("doc-1"));
    }

    #[test]
    fn test_container_identifier_creation() {
        let ident = ContainerIdentifier {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
        };

        assert_eq!(ident.connection_id, "conn-1");
        assert_eq!(ident.database, "mydb");
        assert_eq!(ident.container, "mycoll");
    }

    #[test]
    fn test_import_result_success() {
        let result = ImportResult {
            imported_count: 100,
            failed_count: 0,
            errors: Vec::new(),
            request_charge: 250.5,
            duration_ms: 5000,
            aborted: false,
            backup_path: None,
        };

        assert_eq!(result.imported_count, 100);
        assert_eq!(result.failed_count, 0);
        assert!(result.errors.is_empty());
        assert!(result.request_charge > 0.0);
    }

    #[test]
    fn test_import_result_partial_failure() {
        let result = ImportResult {
            imported_count: 95,
            failed_count: 5,
            errors: vec![
                "Document doc-1: Conflict".to_string(),
                "Document doc-2: Invalid partition key".to_string(),
            ],
            request_charge: 200.0,
            duration_ms: 4500,
            aborted: false,
            backup_path: None,
        };

        assert_eq!(result.imported_count, 95);
        assert_eq!(result.failed_count, 5);
        assert_eq!(result.errors.len(), 2);
    }

    #[test]
    fn test_container_settings_creation() {
        let settings = ContainerSettings {
            id: "my-container".to_string(),
            partition_key_paths: vec!["/tenantId".to_string(), "/userId".to_string()],
            default_ttl: Some(86400),
            client_encryption_policy: None,
            partition_key_kind: None,
            partition_key_version: None,
            geospatial_type: GeospatialType::Geography,
        };

        assert_eq!(settings.id, "my-container");
        assert_eq!(settings.partition_key_paths.len(), 2);
        assert_eq!(settings.default_ttl, Some(86400));
    }

    #[test]
    fn test_container_settings_no_ttl() {
        let settings = ContainerSettings {
            id: "no-ttl-container".to_string(),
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
            connection_id: "conn-1".to_string(),
            database: "testdb".to_string(),
            container: "testcoll".to_string(),
            restore_data: true,
        };

        assert_eq!(request.connection_id, "conn-1");
        assert!(request.restore_data);
    }

    #[test]
    fn test_recreate_container_request_no_restore() {
        let request = RecreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "testdb".to_string(),
            container: "testcoll".to_string(),
            restore_data: false,
        };

        assert!(!request.restore_data);
    }

    #[test]
    fn test_import_result_serialization() {
        let result = ImportResult {
            imported_count: 50,
            failed_count: 2,
            errors: vec!["error1".to_string()],
            request_charge: 100.5,
            duration_ms: 2000,
            aborted: false,
            backup_path: None,
        };

        let serialized = serde_json::to_string(&result).unwrap();
        let deserialized: ImportResult = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.imported_count, 50);
        assert_eq!(deserialized.failed_count, 2);
        assert_eq!(deserialized.errors.len(), 1);
    }

    #[test]
    fn test_extract_partition_key_id_field() {
        // Common pattern: using id as partition key
        let doc = json!({
            "id": "unique-doc-id-123",
            "data": "some data"
        });

        let pk = extract_partition_key_value(&doc, "/id");
        assert_eq!(pk, "unique-doc-id-123");
    }

    #[test]
    fn test_extract_partition_key_float_value() {
        let doc = json!({
            "id": "doc-1",
            "score": 95.5
        });

        let pk = extract_partition_key_value(&doc, "score");
        assert_eq!(pk, "95.5");
    }

    #[test]
    fn test_export_to_file_request_creation() {
        let request = ExportToFileRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
            file_path: "/tmp/export.json".to_string(),
        };

        assert_eq!(request.connection_id, "conn-1");
        assert_eq!(request.database, "mydb");
        assert_eq!(request.container, "mycoll");
        assert_eq!(request.file_path, "/tmp/export.json");
    }

    #[test]
    fn test_export_to_file_result_creation() {
        let result = ExportToFileResult {
            document_count: 50000,
            file_size_bytes: 1024 * 1024 * 250, // 250MB
            duration_ms: 45000,
        };

        assert_eq!(result.document_count, 50000);
        assert_eq!(result.file_size_bytes, 262_144_000);
        assert_eq!(result.duration_ms, 45000);
    }

    #[test]
    fn test_import_from_file_request_creation() {
        let request = ImportFromFileRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
            file_path: "/tmp/import.json".to_string(),
            partition_key_path: "/pk".to_string(),
        };

        assert_eq!(request.connection_id, "conn-1");
        assert_eq!(request.file_path, "/tmp/import.json");
        assert_eq!(request.partition_key_path, "/pk");
    }

    #[test]
    fn test_export_to_file_result_large_file() {
        // Test for 1GB+ file handling
        let result = ExportToFileResult {
            document_count: 500_000,
            file_size_bytes: 1024 * 1024 * 1024, // 1GB
            duration_ms: 300_000,                // 5 minutes
        };

        assert_eq!(result.document_count, 500_000);
        assert_eq!(result.file_size_bytes, 1_073_741_824);
        assert_eq!(result.duration_ms, 300_000);
    }

    #[test]
    fn test_export_to_file_request_serialization() {
        let request = ExportToFileRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "mycoll".to_string(),
            file_path: "/path/to/file.json".to_string(),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        assert!(serialized.contains("file_path"));
        assert!(serialized.contains("/path/to/file.json"));

        let deserialized: ExportToFileRequest = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized.file_path, "/path/to/file.json");
    }

    #[test]
    fn test_export_to_file_result_serialization() {
        let result = ExportToFileResult {
            document_count: 1000,
            file_size_bytes: 50000,
            duration_ms: 5000,
        };

        let serialized = serde_json::to_string(&result).unwrap();
        let deserialized: ExportToFileResult = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.document_count, 1000);
        assert_eq!(deserialized.file_size_bytes, 50000);
        assert_eq!(deserialized.duration_ms, 5000);
    }

    #[test]
    fn test_import_from_file_request_serialization() {
        let request = ImportFromFileRequest {
            connection_id: "conn-1".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            file_path: "/data/export.json".to_string(),
            partition_key_path: "/tenantId".to_string(),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        assert!(serialized.contains("partition_key_path"));
        assert!(serialized.contains("/tenantId"));

        let deserialized: ImportFromFileRequest = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized.partition_key_path, "/tenantId");
    }

    #[test]
    fn test_new_export_format_compatibility() {
        // Test that the new export format (documents first, metadata after)
        // can be correctly parsed
        let json_str = r#"{
            "documents": [{"id": "1", "pk": "a"}, {"id": "2", "pk": "b"}],
            "metadata": {
                "database": "testdb",
                "container": "testcoll",
                "partition_key_paths": ["/pk"],
                "exported_at": "2026-02-07T14:00:00Z",
                "document_count": 2
            }
        }"#;

        let parsed: serde_json::Value = serde_json::from_str(json_str).unwrap();

        let documents = parsed.get("documents").unwrap().as_array().unwrap();
        assert_eq!(documents.len(), 2);

        let metadata = parsed.get("metadata").unwrap();
        assert_eq!(metadata["database"], "testdb");
        assert_eq!(metadata["document_count"], 2);
    }

    #[test]
    fn test_old_export_format_compatibility() {
        // Test that the old export format (metadata first, documents after)
        // can also be correctly parsed
        let json_str = r#"{
            "metadata": {
                "database": "testdb",
                "container": "testcoll",
                "partition_key_paths": ["/pk"],
                "exported_at": "2026-02-07T14:00:00Z",
                "document_count": 2
            },
            "documents": [{"id": "1", "pk": "a"}, {"id": "2", "pk": "b"}]
        }"#;

        let parsed: serde_json::Value = serde_json::from_str(json_str).unwrap();

        let documents = parsed.get("documents").unwrap().as_array().unwrap();
        assert_eq!(documents.len(), 2);
    }

    // ==================== Create/Delete Resource Tests ====================

    #[test]
    fn test_create_database_request_creation() {
        let request = CreateDatabaseRequest {
            connection_id: "conn-1".to_string(),
            database: "new-database".to_string(),
            throughput: None,
        };

        assert_eq!(request.connection_id, "conn-1");
        assert_eq!(request.database, "new-database");
    }

    #[test]
    fn test_create_database_request_serialization() {
        let request = CreateDatabaseRequest {
            connection_id: "conn-1".to_string(),
            database: "my-db".to_string(),
            throughput: None,
        };

        let serialized = serde_json::to_string(&request).unwrap();
        assert!(serialized.contains("connection_id"));
        assert!(serialized.contains("my-db"));

        let deserialized: CreateDatabaseRequest = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized.connection_id, "conn-1");
        assert_eq!(deserialized.database, "my-db");
    }

    #[test]
    fn test_create_container_request_creation() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "new-container".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            throughput: None,
        };

        assert_eq!(request.connection_id, "conn-1");
        assert_eq!(request.database, "mydb");
        assert_eq!(request.container, "new-container");
        assert_eq!(request.partition_key_paths, vec!["/pk"]);
        assert!(request.throughput.is_none());
    }

    #[test]
    fn test_create_container_request_with_manual_throughput() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "throughput-coll".to_string(),
            partition_key_paths: vec!["/id".to_string()],
            throughput: Some(ThroughputConfig::Manual { rus: 400 }),
        };

        match &request.throughput {
            Some(ThroughputConfig::Manual { rus }) => assert_eq!(*rus, 400),
            _ => panic!("Expected Manual throughput"),
        }
    }

    #[test]
    fn test_create_container_request_with_autoscale_throughput() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "autoscale-coll".to_string(),
            partition_key_paths: vec!["/id".to_string()],
            throughput: Some(ThroughputConfig::Autoscale { max_rus: 4000 }),
        };

        match &request.throughput {
            Some(ThroughputConfig::Autoscale { max_rus }) => assert_eq!(*max_rus, 4000),
            _ => panic!("Expected Autoscale throughput"),
        }
    }

    #[test]
    fn test_create_container_request_composite_partition_keys() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "mydb".to_string(),
            container: "multi-pk".to_string(),
            partition_key_paths: vec![
                "/tenant".to_string(),
                "/region".to_string(),
                "/userId".to_string(),
            ],
            throughput: None,
        };

        assert_eq!(request.partition_key_paths.len(), 3);
        assert_eq!(request.partition_key_paths[0], "/tenant");
        assert_eq!(request.partition_key_paths[1], "/region");
        assert_eq!(request.partition_key_paths[2], "/userId");
    }

    #[test]
    fn test_create_container_request_serialization() {
        let request = CreateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            partition_key_paths: vec!["/pk".to_string()],
            throughput: Some(ThroughputConfig::Manual { rus: 1000 }),
        };

        let serialized = serde_json::to_string(&request).unwrap();
        let deserialized: CreateContainerRequest = serde_json::from_str(&serialized).unwrap();

        assert_eq!(deserialized.container, "coll");
        assert_eq!(deserialized.partition_key_paths, vec!["/pk"]);
        match deserialized.throughput {
            Some(ThroughputConfig::Manual { rus }) => assert_eq!(rus, 1000),
            _ => panic!("Expected Manual throughput after deserialization"),
        }
    }

    #[test]
    fn test_throughput_config_manual_serialization() {
        let config = ThroughputConfig::Manual { rus: 800 };
        let serialized = serde_json::to_string(&config).unwrap();
        assert!(serialized.contains("\"type\":\"manual\""));
        assert!(serialized.contains("\"rus\":800"));
    }

    #[test]
    fn test_throughput_config_autoscale_serialization() {
        let config = ThroughputConfig::Autoscale { max_rus: 10000 };
        let serialized = serde_json::to_string(&config).unwrap();
        assert!(serialized.contains("\"type\":\"autoscale\""));
        assert!(serialized.contains("\"max_rus\":10000"));
    }

    #[test]
    fn test_throughput_config_roundtrip() {
        // Manual roundtrip
        let manual = ThroughputConfig::Manual { rus: 500 };
        let json = serde_json::to_string(&manual).unwrap();
        let back: ThroughputConfig = serde_json::from_str(&json).unwrap();
        match back {
            ThroughputConfig::Manual { rus } => assert_eq!(rus, 500),
            _ => panic!("Roundtrip failed for Manual"),
        }

        // Autoscale roundtrip
        let autoscale = ThroughputConfig::Autoscale { max_rus: 20000 };
        let json = serde_json::to_string(&autoscale).unwrap();
        let back: ThroughputConfig = serde_json::from_str(&json).unwrap();
        match back {
            ThroughputConfig::Autoscale { max_rus } => assert_eq!(max_rus, 20000),
            _ => panic!("Roundtrip failed for Autoscale"),
        }
    }

    #[test]
    fn test_partition_key_path_validation_logic() {
        // Valid partition key paths
        let valid_paths = vec!["/pk", "/id", "/tenant/region", "/metadata/category"];
        for path in &valid_paths {
            assert!(path.starts_with('/'), "Path should start with /: {}", path);
            assert!(
                path.len() >= 2,
                "Path should have field name after /: {}",
                path
            );
        }

        // Invalid partition key paths
        let invalid_paths = vec!["pk", "id", ""];
        for path in &invalid_paths {
            assert!(
                !path.starts_with('/'),
                "Path should not start with /: {}",
                path
            );
        }
    }

    #[test]
    fn test_database_name_validation_logic() {
        // Non-empty names are valid
        let valid_names = vec!["mydb", "test-database", "db_01", "Production"];
        for name in valid_names {
            assert!(!name.trim().is_empty());
        }

        // Empty or whitespace-only names are invalid
        let invalid_names = vec!["", "  ", "\t", "\n"];
        for name in invalid_names {
            assert!(name.trim().is_empty());
        }
    }

    #[test]
    fn test_container_identifier_for_delete() {
        let ident = ContainerIdentifier {
            connection_id: "conn-1".to_string(),
            database: "db-to-delete-from".to_string(),
            container: "container-to-delete".to_string(),
        };

        assert_eq!(ident.connection_id, "conn-1");
        assert_eq!(ident.database, "db-to-delete-from");
        assert_eq!(ident.container, "container-to-delete");

        // Verify serialization works (needed for Tauri IPC)
        let serialized = serde_json::to_string(&ident).unwrap();
        let deserialized: ContainerIdentifier = serde_json::from_str(&serialized).unwrap();
        assert_eq!(deserialized.connection_id, "conn-1");
        assert_eq!(deserialized.container, "container-to-delete");
    }

    // ==================== Document Update/Delete Tests ====================

    #[test]
    fn test_document_must_have_id_for_save() {
        // save_document extracts doc["id"] — must be a string
        let with_id = json!({"id": "doc-1", "name": "Test"});
        assert!(with_id["id"].as_str().is_some());

        let without_id = json!({"name": "Test"});
        assert!(without_id["id"].as_str().is_none());

        let empty_id = json!({"id": "", "name": "Test"});
        assert_eq!(empty_id["id"].as_str().unwrap(), "");

        let numeric_id = json!({"id": 123, "name": "Test"});
        assert!(numeric_id["id"].as_str().is_none()); // number is not a string
    }

    #[test]
    fn test_document_identifier_from_frontend_json() {
        // Simulates the JSON payload sent by the TypeScript frontend via Tauri IPC
        let json_str = r#"{
            "connection_id": "conn-abc",
            "database": "mydb",
            "container": "users",
            "document_id": "user-42",
            "partition_key_value": "tenant-1"
        }"#;

        let ident: DocumentIdentifier = serde_json::from_str(json_str).unwrap();
        assert_eq!(ident.connection_id, "conn-abc");
        assert_eq!(ident.database, "mydb");
        assert_eq!(ident.container, "users");
        assert_eq!(ident.document_id, "user-42");
        assert_eq!(ident.partition_key_value, "tenant-1");
    }

    #[test]
    fn test_document_identifier_special_characters() {
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "db with spaces".to_string(),
            container: "my-container_v2".to_string(),
            document_id: "doc:123/sub".to_string(),
            partition_key_value: "pk/with/slashes".to_string(),
        };

        let json = serde_json::to_string(&ident).unwrap();
        let back: DocumentIdentifier = serde_json::from_str(&json).unwrap();
        assert_eq!(back.document_id, "doc:123/sub");
        assert_eq!(back.partition_key_value, "pk/with/slashes");
    }

    #[test]
    fn test_document_identifier_unicode() {
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "日本語db".to_string(),
            container: "контейнер".to_string(),
            document_id: "doc-émoji-🚀".to_string(),
            partition_key_value: "中文分区键".to_string(),
        };

        let json = serde_json::to_string(&ident).unwrap();
        let back: DocumentIdentifier = serde_json::from_str(&json).unwrap();
        assert_eq!(back.document_id, "doc-émoji-🚀");
        assert_eq!(back.partition_key_value, "中文分区键");
    }

    #[test]
    fn test_document_save_payload_structure() {
        // Verify a realistic save_document payload
        let doc = json!({
            "id": "order-2024-001",
            "customerId": "cust-42",
            "items": [
                {"sku": "ITEM-A", "qty": 2, "price": 29.99},
                {"sku": "ITEM-B", "qty": 1, "price": 49.99}
            ],
            "total": 109.97,
            "status": "pending"
        });

        assert_eq!(doc["id"].as_str().unwrap(), "order-2024-001");
        assert!(doc["items"].is_array());
        assert_eq!(doc["items"].as_array().unwrap().len(), 2);
        assert_eq!(doc["total"].as_f64().unwrap(), 109.97);
    }

    #[test]
    fn test_document_with_system_properties() {
        // Cosmos DB adds system properties; verify they survive serialization
        let doc = json!({
            "id": "doc-1",
            "pk": "partition-1",
            "data": "user data",
            "_rid": "abc123",
            "_self": "dbs/db/colls/coll/docs/doc-1",
            "_etag": "\"00000000-0000-0000-0000-000000000001\"",
            "_attachments": "attachments/",
            "_ts": 1707321600
        });

        let serialized = serde_json::to_string(&doc).unwrap();
        let back: serde_json::Value = serde_json::from_str(&serialized).unwrap();

        assert!(!back["_etag"].as_str().unwrap().is_empty());
        assert_eq!(back["_ts"].as_i64().unwrap(), 1707321600);
        assert_eq!(back["id"], "doc-1");
    }

    #[test]
    fn test_document_update_preserves_all_fields() {
        // When updating, the full document is sent — verify no field loss
        let original = json!({
            "id": "doc-1",
            "pk": "p1",
            "name": "Alice",
            "age": 30,
            "tags": ["admin", "user"],
            "address": {"city": "Seattle", "zip": "98101"}
        });

        // Simulate editing: change name and add a field
        let mut edited = original.clone();
        edited["name"] = json!("Alice Updated");
        edited["email"] = json!("alice@example.com");

        assert_eq!(edited["id"], "doc-1"); // id preserved
        assert_eq!(edited["pk"], "p1"); // pk preserved
        assert_eq!(edited["name"], "Alice Updated"); // changed
        assert_eq!(edited["email"], "alice@example.com"); // added
        assert_eq!(edited["tags"].as_array().unwrap().len(), 2); // preserved
        assert_eq!(edited["address"]["city"], "Seattle"); // nested preserved
    }

    #[test]
    fn test_document_delete_identifier_matches_save_context() {
        // The delete identifier should match the save context
        let connection_id = "conn-1";
        let database = "testdb";
        let container = "users";
        let doc_id = "user-42";
        let pk_value = "tenant-1";

        let ident = DocumentIdentifier {
            connection_id: connection_id.to_string(),
            database: database.to_string(),
            container: container.to_string(),
            document_id: doc_id.to_string(),
            partition_key_value: pk_value.to_string(),
        };

        // All fields must match the context used for save/update
        assert_eq!(ident.connection_id, connection_id);
        assert_eq!(ident.database, database);
        assert_eq!(ident.container, container);
        assert_eq!(ident.document_id, doc_id);
        assert_eq!(ident.partition_key_value, pk_value);
    }

    #[test]
    fn test_extract_partition_key_from_document_for_operations() {
        // Document operations need the partition key extracted from the document
        let doc = json!({
            "id": "order-1",
            "tenantId": "tenant-abc",
            "data": "payload"
        });

        let pk = extract_partition_key_value(&doc, "tenantId");
        assert_eq!(pk, "tenant-abc");

        // This should match what the frontend sends as partition_key_value
        let ident = DocumentIdentifier {
            connection_id: "c".to_string(),
            database: "d".to_string(),
            container: "col".to_string(),
            document_id: "order-1".to_string(),
            partition_key_value: pk.clone(),
        };
        assert_eq!(ident.partition_key_value, "tenant-abc");
    }

    #[test]
    fn test_extract_partition_key_null_value() {
        let doc = json!({
            "id": "doc-1",
            "pk": null
        });

        let pk = extract_partition_key_value(&doc, "pk");
        assert_eq!(pk, "null");
    }

    #[test]
    fn test_extract_partition_key_array_value() {
        let doc = json!({
            "id": "doc-1",
            "pk": ["a", "b", "c"]
        });

        let pk = extract_partition_key_value(&doc, "pk");
        // Array values are serialized to JSON string
        assert!(pk.contains("a"));
        assert!(pk.contains("b"));
    }

    #[test]
    fn test_extract_partition_key_object_value() {
        let doc = json!({
            "id": "doc-1",
            "pk": {"nested": "value"}
        });

        let pk = extract_partition_key_value(&doc, "pk");
        assert!(pk.contains("nested"));
        assert!(pk.contains("value"));
    }

    #[test]
    fn test_extract_partition_key_components_single_path_string() {
        let doc = json!({
            "id": "doc-1",
            "tenantId": "tenant-a"
        });

        let components = extract_partition_key_components(&doc, &[String::from("/tenantId")]);
        let header = partition_components_to_header(components);
        assert_eq!(header, r#"["tenant-a"]"#);
    }

    #[test]
    fn test_extract_partition_key_components_single_path_number() {
        let doc = json!({
            "id": "doc-1",
            "tenantId": 42
        });

        let components = extract_partition_key_components(&doc, &[String::from("/tenantId")]);
        let header = partition_components_to_header(components);
        assert_eq!(header, r#"[42]"#);
    }

    #[test]
    fn test_extract_partition_key_components_hierarchical() {
        let doc = json!({
            "id": "doc-1",
            "tenantId": "tenant-a",
            "regionId": "us-east"
        });

        let components = extract_partition_key_components(
            &doc,
            &[String::from("/tenantId"), String::from("/regionId")],
        );
        let header = partition_components_to_header(components);
        assert_eq!(header, r#"["tenant-a","us-east"]"#);
    }

    #[test]
    fn test_extract_partition_key_components_missing_field_maps_to_null() {
        let doc = json!({
            "id": "doc-1",
            "tenantId": "tenant-a"
        });

        let components = extract_partition_key_components(
            &doc,
            &[String::from("/tenantId"), String::from("/regionId")],
        );
        let header = partition_components_to_header(components);
        assert_eq!(header, r#"["tenant-a",null]"#);
    }

    #[test]
    fn test_extract_partition_key_components_empty_paths_uses_root_value() {
        let doc = json!("root-pk");
        let components = extract_partition_key_components(&doc, &[]);
        let header = partition_components_to_header(components);
        assert_eq!(header, r#"["root-pk"]"#);
    }

    #[test]
    fn test_resolve_partition_key_paths_prefers_metadata() {
        let metadata = vec![String::from("/tenant"), String::from("/region")];
        let resolved = resolve_partition_key_paths(&metadata, "/pk");
        assert_eq!(resolved, metadata);
    }

    #[test]
    fn test_resolve_partition_key_paths_uses_fallback_when_metadata_empty() {
        let resolved = resolve_partition_key_paths(&[], "/pk");
        assert_eq!(resolved, vec![String::from("/pk")]);
    }

    #[test]
    fn test_resolve_partition_key_paths_empty_when_no_metadata_and_no_fallback() {
        let resolved = resolve_partition_key_paths(&[], "   ");
        assert!(resolved.is_empty());
    }

    #[test]
    fn test_validate_duplicate_container_request_valid() {
        let request = DuplicateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "db-1".to_string(),
            source_container: "source".to_string(),
            target_container: "target".to_string(),
            copy_data: true,
        };

        assert!(validate_duplicate_container_request(&request).is_ok());
    }

    #[test]
    fn test_validate_duplicate_container_request_rejects_empty_source() {
        let request = DuplicateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "db-1".to_string(),
            source_container: "   ".to_string(),
            target_container: "target".to_string(),
            copy_data: true,
        };

        let err =
            validate_duplicate_container_request(&request).expect_err("expected invalid input");
        assert!(matches!(err, AppError::InvalidInput(_)));
        assert!(err
            .to_string()
            .contains("Source container name cannot be empty"));
    }

    #[test]
    fn test_validate_duplicate_container_request_rejects_empty_target() {
        let request = DuplicateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "db-1".to_string(),
            source_container: "source".to_string(),
            target_container: "   ".to_string(),
            copy_data: true,
        };

        let err =
            validate_duplicate_container_request(&request).expect_err("expected invalid input");
        assert!(matches!(err, AppError::InvalidInput(_)));
        assert!(err
            .to_string()
            .contains("Target container name cannot be empty"));
    }

    #[test]
    fn test_validate_duplicate_container_request_rejects_same_name() {
        let request = DuplicateContainerRequest {
            connection_id: "conn-1".to_string(),
            database: "db-1".to_string(),
            source_container: "same".to_string(),
            target_container: "same".to_string(),
            copy_data: false,
        };

        let err =
            validate_duplicate_container_request(&request).expect_err("expected invalid input");
        assert!(matches!(err, AppError::InvalidInput(_)));
        assert!(err
            .to_string()
            .contains("Target container must be different from source container"));
    }

    #[test]
    fn test_build_container_action_progress_payload() {
        let payload = build_container_action_progress(
            "recreate_container",
            "restore_started",
            "Restoring data from backup",
            ProgressTarget::new("conn-1", "db-1", "coll-1"),
            Some(25),
            Some(100),
        );

        let serialized = serde_json::to_value(&payload).expect("serialize payload");
        assert_eq!(serialized["operation"], "recreate_container");
        assert_eq!(serialized["stage"], "restore_started");
        assert_eq!(serialized["message"], "Restoring data from backup");
        assert_eq!(serialized["connectionId"], "conn-1");
        assert_eq!(serialized["database"], "db-1");
        assert_eq!(serialized["container"], "coll-1");
        assert_eq!(serialized["processed"], 25);
        assert_eq!(serialized["total"], 100);
    }

    #[test]
    fn test_document_result_update_after_save() {
        // Simulate the result update logic that happens after save_document
        let original_results = vec![
            json!({"id": "1", "name": "Alice"}),
            json!({"id": "2", "name": "Bob"}),
            json!({"id": "3", "name": "Charlie"}),
        ];

        // "Server returned" updated document
        let updated_doc = json!({"id": "2", "name": "Bob Updated", "_ts": 1234567890});

        // Replace in the local results (index 1)
        let mut documents = original_results.clone();
        let selected_index = 1;
        documents[selected_index] = updated_doc.clone();

        assert_eq!(documents.len(), 3);
        assert_eq!(documents[0]["name"], "Alice"); // unchanged
        assert_eq!(documents[1]["name"], "Bob Updated"); // updated
        assert_eq!(documents[1]["_ts"], 1234567890); // server field added
        assert_eq!(documents[2]["name"], "Charlie"); // unchanged
    }

    #[test]
    fn test_document_result_removal_after_delete() {
        // Simulate the result update logic after delete_document
        let original_results = vec![
            json!({"id": "1", "name": "Alice"}),
            json!({"id": "2", "name": "Bob"}),
            json!({"id": "3", "name": "Charlie"}),
        ];

        let deleted_id = "2";
        let documents: Vec<serde_json::Value> = original_results
            .into_iter()
            .filter(|d| d["id"].as_str() != Some(deleted_id))
            .collect();

        assert_eq!(documents.len(), 2);
        assert_eq!(documents[0]["id"], "1");
        assert_eq!(documents[1]["id"], "3");
    }

    #[test]
    fn test_document_json_parse_error_scenarios() {
        // These are invalid JSON strings that would fail in the frontend's JSON.parse
        let invalid_jsons = vec![
            "{invalid}",
            "{'single': 'quotes'}",
            "{\"unclosed\": ",
            "",
            "null",
        ];

        for input in invalid_jsons {
            let result: Result<serde_json::Value, _> = serde_json::from_str(input);
            if let Ok(val) = result {
                // "null" parses as a valid JSON value but isn't an object
                assert!(!val.is_object() || input == "null");
            }
        }
    }

    #[test]
    fn test_max_items_clamping_logic() {
        // The execute_query clamps max_items to MAX_ITEMS_LIMIT
        let test_cases: Vec<(Option<i32>, usize)> = vec![
            (None, DEFAULT_MAX_ITEMS),
            (Some(50), 50),
            (Some(100), 100),
            (Some(10000), MAX_ITEMS_LIMIT),
            (Some(99999), MAX_ITEMS_LIMIT), // clamped
            (Some(1), 1),
        ];

        for (input, expected) in test_cases {
            let result = match input {
                Some(n) if n <= 0 => continue, // invalid, would error
                Some(n) => (n as usize).min(MAX_ITEMS_LIMIT),
                None => DEFAULT_MAX_ITEMS,
            };
            assert_eq!(result, expected, "Failed for input {:?}", input);
        }
    }

    #[test]
    fn test_max_items_invalid_values() {
        // Negative and zero values should be rejected
        let invalid_values = vec![0, -1, -100];
        for val in invalid_values {
            assert!(val <= 0, "Value {} should be invalid", val);
        }
    }

    // ==================== validate_document_id Tests ====================

    #[test]
    fn test_validate_document_id_valid() {
        let doc = json!({"id": "doc-1", "name": "Test"});
        let result = validate_document_id(&doc);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "doc-1");
    }

    #[test]
    fn test_validate_document_id_missing() {
        let doc = json!({"name": "Test"});
        let result = validate_document_id(&doc);
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("must have an 'id' field"));
    }

    #[test]
    fn test_validate_document_id_empty() {
        let doc = json!({"id": "", "name": "Test"});
        let result = validate_document_id(&doc);
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("cannot be empty"));
    }

    #[test]
    fn test_validate_document_id_numeric_rejected() {
        let doc = json!({"id": 123});
        let result = validate_document_id(&doc);
        assert!(result.is_err());
        assert!(result
            .unwrap_err()
            .to_string()
            .contains("must have an 'id' field"));
    }

    #[test]
    fn test_validate_document_id_null_rejected() {
        let doc = json!({"id": null});
        let result = validate_document_id(&doc);
        assert!(result.is_err());
    }

    #[test]
    fn test_validate_document_id_boolean_rejected() {
        let doc = json!({"id": true});
        let result = validate_document_id(&doc);
        assert!(result.is_err());
    }

    #[test]
    fn test_validate_document_id_object_rejected() {
        let doc = json!({"id": {"nested": "value"}});
        let result = validate_document_id(&doc);
        assert!(result.is_err());
    }

    #[test]
    fn test_validate_document_id_array_rejected() {
        let doc = json!({"id": ["a", "b"]});
        let result = validate_document_id(&doc);
        assert!(result.is_err());
    }

    #[test]
    fn test_validate_document_id_unicode() {
        let doc = json!({"id": "日本語ドキュメント"});
        let result = validate_document_id(&doc);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "日本語ドキュメント");
    }

    #[test]
    fn test_validate_document_id_special_chars() {
        let doc = json!({"id": "doc:123/sub-item_v2"});
        let result = validate_document_id(&doc);
        assert!(result.is_ok());
        assert_eq!(result.unwrap(), "doc:123/sub-item_v2");
    }

    #[test]
    fn test_validate_document_id_uuid_format() {
        let doc = json!({"id": "550e8400-e29b-41d4-a716-446655440000"});
        let result = validate_document_id(&doc);
        assert!(result.is_ok());
    }

    #[test]
    fn test_validate_document_id_whitespace_only() {
        // Whitespace-only is technically not empty (no trim), allowed by Cosmos DB
        let doc = json!({"id": "   "});
        let result = validate_document_id(&doc);
        assert!(result.is_ok());
    }

    // ==================== Update/Delete Document Integration Tests ====================

    #[test]
    fn test_update_document_requires_id_field() {
        // update_document validates document has a string "id"
        let valid_docs = vec![
            json!({"id": "doc-1", "data": "test"}),
            json!({"id": "a", "x": 1}),
            json!({"id": "very-long-id-that-is-still-valid-for-cosmos-db", "y": 2}),
        ];
        for doc in valid_docs {
            assert!(validate_document_id(&doc).is_ok());
        }

        let invalid_docs = vec![
            json!({"data": "no id field"}),
            json!({"id": 42}),
            json!({"id": ""}),
            json!({"ID": "wrong-case"}), // case sensitive
        ];
        for doc in invalid_docs {
            assert!(validate_document_id(&doc).is_err());
        }
    }

    #[test]
    fn test_delete_document_identifier_roundtrip() {
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "testdb".to_string(),
            container: "users".to_string(),
            document_id: "user-42".to_string(),
            partition_key_value: "tenant-1".to_string(),
        };

        // Simulates Tauri IPC serialization/deserialization
        let json = serde_json::to_string(&ident).unwrap();
        let back: DocumentIdentifier = serde_json::from_str(&json).unwrap();
        assert_eq!(back, ident);
    }

    #[test]
    fn test_update_then_delete_same_document() {
        // Simulates updating a document then deleting it
        let connection_id = "conn-1";
        let database = "db";
        let container = "coll";

        // Document to update
        let doc = json!({
            "id": "doc-to-update-then-delete",
            "pk": "partition-1",
            "status": "updated"
        });
        let doc_id = validate_document_id(&doc).unwrap();
        assert_eq!(doc_id, "doc-to-update-then-delete");

        // Build delete identifier from the same context
        let delete_ident = DocumentIdentifier {
            connection_id: connection_id.to_string(),
            database: database.to_string(),
            container: container.to_string(),
            document_id: doc_id.clone(),
            partition_key_value: "partition-1".to_string(),
        };
        assert_eq!(delete_ident.document_id, doc_id);
    }

    #[test]
    fn test_update_document_preserves_system_properties() {
        // When editing in the UI, system properties should be preserved
        let server_doc = json!({
            "id": "doc-1",
            "pk": "p1",
            "name": "Alice",
            "_rid": "abc123",
            "_self": "dbs/db/colls/c/docs/doc-1",
            "_etag": "\"00000001\"",
            "_ts": 1707300000,
            "_attachments": "attachments/"
        });

        // User edits name
        let mut edited = server_doc.clone();
        edited["name"] = json!("Alice Updated");

        // Validate the edited doc can be used for update
        let doc_id = validate_document_id(&edited).unwrap();
        assert_eq!(doc_id, "doc-1");

        // System properties are still present
        assert!(edited.get("_etag").is_some());
        assert!(edited.get("_ts").is_some());
        assert!(edited.get("_rid").is_some());
    }

    #[test]
    fn test_delete_document_identifier_with_empty_partition_key() {
        // Some containers use empty string as partition key
        let ident = DocumentIdentifier {
            connection_id: "conn-1".to_string(),
            database: "db".to_string(),
            container: "coll".to_string(),
            document_id: "doc-1".to_string(),
            partition_key_value: "".to_string(),
        };

        let json = serde_json::to_string(&ident).unwrap();
        let back: DocumentIdentifier = serde_json::from_str(&json).unwrap();
        assert_eq!(back.partition_key_value, "");
    }

    #[test]
    fn test_extract_subscription_id_from_resource_id_valid() {
        let resource_id = "/subscriptions/12345678-1234-1234-1234-1234567890ab/resourceGroups/rg/providers/Microsoft.DocumentDB/databaseAccounts/acct";
        let parsed = extract_subscription_id_from_resource_id(resource_id);
        assert_eq!(
            parsed.as_deref(),
            Some("12345678-1234-1234-1234-1234567890ab")
        );
    }

    #[test]
    fn test_extract_subscription_id_from_resource_id_missing() {
        let parsed = extract_subscription_id_from_resource_id("/resourceGroups/rg/providers/foo");
        assert!(parsed.is_none());
    }

    #[test]
    fn test_extract_subscription_id_from_resource_id_empty_segment() {
        let parsed = extract_subscription_id_from_resource_id("/subscriptions//resourceGroups/rg");
        assert!(parsed.is_none());
    }

    #[test]
    fn test_normalize_cosmos_endpoint_trims_and_lowercases() {
        let normalized = normalize_cosmos_endpoint(" HTTPS://ACCT.Documents.Azure.com:443/// ");
        assert_eq!(normalized, "https://acct.documents.azure.com:443");
    }

    #[test]
    fn test_resolve_cosmos_account_from_endpoint_exact_and_normalized() {
        let accounts = vec![
            AzureCliCosmosAccount {
                id: "1".to_string(),
                name: "acct-a".to_string(),
                resource_group: "rg-a".to_string(),
                endpoint: "https://acct-a.documents.azure.com:443/".to_string(),
                subscription_id: Some("sub-a".to_string()),
            },
            AzureCliCosmosAccount {
                id: "2".to_string(),
                name: "acct-b".to_string(),
                resource_group: "rg-b".to_string(),
                endpoint: "https://acct-b.documents.azure.com:443".to_string(),
                subscription_id: None,
            },
        ];

        let found = resolve_cosmos_account_from_endpoint(
            &accounts,
            "https://ACCT-A.documents.azure.com:443",
        )
        .expect("expected endpoint match");
        assert_eq!(found.id, "1");
    }

    #[test]
    fn test_resolve_cosmos_account_from_endpoint_not_found() {
        let accounts = vec![AzureCliCosmosAccount {
            id: "1".to_string(),
            name: "acct-a".to_string(),
            resource_group: "rg-a".to_string(),
            endpoint: "https://acct-a.documents.azure.com:443/".to_string(),
            subscription_id: Some("sub-a".to_string()),
        }];

        let found = resolve_cosmos_account_from_endpoint(
            &accounts,
            "https://missing.documents.azure.com:443",
        );
        assert!(found.is_none());
    }

    // --- command tests over the faked data plane -------------------------

    #[tokio::test]
    async fn list_databases_returns_what_the_service_reports() {
        let (app, api) = app_with(FakeCosmosApi::new().with_databases(vec!["orders", "audit"]));

        let databases = list_databases(app.handle().clone(), "conn-1".to_string())
            .await
            .expect("list should succeed");

        assert_eq!(
            databases.iter().map(|d| d.id.as_str()).collect::<Vec<_>>(),
            vec!["orders", "audit"]
        );
        assert_eq!(api.call_count("list_databases"), 1);
    }

    #[tokio::test]
    async fn list_databases_rejects_an_unknown_connection() {
        let (app, api) = app_with(FakeCosmosApi::new());

        let err = list_databases(app.handle().clone(), "missing".to_string())
            .await
            .expect_err("unknown connection must fail");

        assert!(matches!(err, AppError::NotFound(_)));
        // The failure is local; the data plane is never reached.
        assert_eq!(api.call_count("list_databases"), 0);
    }

    #[tokio::test]
    async fn list_containers_passes_the_database_through() {
        let (app, api) = app_with(FakeCosmosApi::new().with_containers(vec![ContainerInfo {
            id: "items".to_string(),
            partition_key_paths: vec!["/tenantId".to_string()],
            client_encryption_policy: None,
        }]));

        let containers = list_containers(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
        )
        .await
        .expect("list should succeed");

        assert_eq!(containers.len(), 1);
        assert_eq!(
            api.args_for("list_containers"),
            Some(vec!["orders".to_string()])
        );
    }

    #[tokio::test]
    async fn test_connection_checks_reachability_and_client_construction() {
        let (app, api) = app_with(FakeCosmosApi::new().with_databases(vec!["orders"]));

        assert!(test_connection(app.handle().clone(), "conn-1".to_string())
            .await
            .expect("connection test should pass"));

        // Both the listing probe and the client construction check must run.
        assert_eq!(api.call_count("list_databases"), 1);
        assert_eq!(api.call_count("ensure_client_available"), 1);
    }

    #[tokio::test]
    async fn test_connection_surfaces_a_listing_failure() {
        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_databases_error(AppError::Cosmos("401: Unauthorized".to_string())),
        );

        let err = test_connection(app.handle().clone(), "conn-1".to_string())
            .await
            .expect_err("must fail");

        assert!(err.to_string().contains("401"));
    }

    #[tokio::test]
    async fn test_connection_explains_a_403_for_an_entra_id_profile() {
        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_databases_error(AppError::Cosmos("403: Forbidden".to_string())),
        );
        let mut profile = test_connection_profile();
        profile.auth_mode = AuthMode::EntraId;
        crate::store::save_connection(app.handle(), profile).unwrap();

        let err = test_connection(app.handle().clone(), "conn-1".to_string())
            .await
            .expect_err("must fail");

        assert!(err.to_string().contains("data-plane role"));
    }

    #[tokio::test]
    async fn execute_query_aggregates_charge_and_stats_across_pages() {
        let pages = vec![
            QueryPage {
                items: vec![json!({ "id": "a" })],
                request_charge: Some(2.5),
                activity_id: Some("activity-1".to_string()),
                query_metrics: None,
                continuation: Some("token".to_string()),
            },
            QueryPage {
                items: vec![json!({ "id": "b" })],
                request_charge: Some(1.5),
                activity_id: Some("activity-2".to_string()),
                query_metrics: None,
                continuation: None,
            },
        ];
        let (app, api) = app_with(FakeCosmosApi::new().with_query_pages(pages));

        let result = execute_query(
            app.handle().clone(),
            QueryRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                query: "SELECT * FROM c".to_string(),
                partition_key_value: None,
                max_items: None,
            },
        )
        .await
        .expect("query should succeed");

        assert_eq!(result.count, 2);
        assert_eq!(result.request_charge, 4.0);
        assert_eq!(result.query_stats.round_trips, 2);
        // The first activity id wins; later pages do not overwrite it.
        assert_eq!(
            result.query_stats.activity_id,
            Some("activity-1".to_string())
        );
        assert!(!result.query_stats.has_more_results);
        assert_eq!(api.call_count("query_documents"), 1);
    }

    #[tokio::test]
    async fn execute_query_stops_at_max_items_and_reports_more_results() {
        let pages = vec![QueryPage {
            items: vec![
                json!({ "id": "a" }),
                json!({ "id": "b" }),
                json!({ "id": "c" }),
            ],
            request_charge: Some(1.0),
            activity_id: None,
            query_metrics: None,
            continuation: Some("token".to_string()),
        }];
        let (app, _) = app_with(FakeCosmosApi::new().with_query_pages(pages));

        let result = execute_query(
            app.handle().clone(),
            QueryRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                query: "SELECT * FROM c".to_string(),
                partition_key_value: None,
                max_items: Some(2),
            },
        )
        .await
        .expect("query should succeed");

        assert_eq!(result.count, 2);
        // A continuation token alongside truncation means more rows exist.
        assert!(result.query_stats.has_more_results);
    }

    #[tokio::test]
    async fn execute_query_rejects_a_non_positive_max_items() {
        let (app, api) = app_with(FakeCosmosApi::new());

        let err = execute_query(
            app.handle().clone(),
            QueryRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                query: "SELECT * FROM c".to_string(),
                partition_key_value: None,
                max_items: Some(0),
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        // Validation happens before any network work.
        assert_eq!(api.call_count("query_documents"), 0);
    }

    #[tokio::test]
    async fn execute_query_scopes_to_a_partition_when_a_key_is_supplied() {
        let (app, api) = app_with(FakeCosmosApi::new().with_documents(vec![json!({ "id": "a" })]));

        execute_query(
            app.handle().clone(),
            QueryRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                query: "SELECT * FROM c".to_string(),
                partition_key_value: Some("tenant-a".to_string()),
                max_items: None,
            },
        )
        .await
        .expect("query should succeed");

        let args = api.args_for("query_documents").unwrap();
        assert_ne!(args[3], "cross-partition");
    }

    #[tokio::test]
    async fn execute_query_runs_cross_partition_for_a_blank_key() {
        let (app, api) = app_with(FakeCosmosApi::new().with_documents(vec![json!({ "id": "a" })]));

        execute_query(
            app.handle().clone(),
            QueryRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                query: "SELECT * FROM c".to_string(),
                // Whitespace is treated as absent rather than as a real key.
                partition_key_value: Some("   ".to_string()),
                max_items: None,
            },
        )
        .await
        .expect("query should succeed");

        let args = api.args_for("query_documents").unwrap();
        assert_eq!(args[3], "cross-partition");
    }

    #[tokio::test]
    async fn delete_document_forwards_the_identifier() {
        let (app, api) = app_with(FakeCosmosApi::new());

        delete_document(
            app.handle().clone(),
            DocumentIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                document_id: "doc-1".to_string(),
                partition_key_value: "tenant-a".to_string(),
            },
        )
        .await
        .expect("delete should succeed");

        assert_eq!(api.call_count("delete_document"), 1);
    }

    #[tokio::test]
    async fn delete_document_surfaces_a_service_failure() {
        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_delete_document_result(Err(AppError::Cosmos("404: NotFound".to_string()))),
        );

        let err = delete_document(
            app.handle().clone(),
            DocumentIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                document_id: "missing".to_string(),
                partition_key_value: "tenant-a".to_string(),
            },
        )
        .await
        .expect_err("must fail");

        assert!(err.to_string().contains("404"));
    }

    #[tokio::test]
    async fn create_database_rejects_a_blank_name() {
        let (app, api) = app_with(FakeCosmosApi::new());

        let err = create_database(
            app.handle().clone(),
            CreateDatabaseRequest {
                connection_id: "conn-1".to_string(),
                database: "   ".to_string(),
                throughput: None,
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        assert_eq!(api.call_count("create_database"), 0);
    }

    #[tokio::test]
    async fn create_database_trims_and_forwards_the_name() {
        let (app, api) = app_with(FakeCosmosApi::new());

        create_database(
            app.handle().clone(),
            CreateDatabaseRequest {
                connection_id: "conn-1".to_string(),
                database: "  orders  ".to_string(),
                throughput: None,
            },
        )
        .await
        .expect("create should succeed");

        assert_eq!(
            api.args_for("create_database"),
            Some(vec!["orders".to_string(), "None".to_string()])
        );
    }

    #[tokio::test]
    async fn create_database_forwards_shared_throughput() {
        let (app, api) = app_with(FakeCosmosApi::new());

        create_database(
            app.handle().clone(),
            CreateDatabaseRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                throughput: Some(ThroughputConfig::Autoscale { max_rus: 4000 }),
            },
        )
        .await
        .expect("create should succeed");

        let args = api.args_for("create_database").expect("recorded call");
        assert_eq!(args[0], "orders");
        assert!(args[1].contains("Autoscale"), "got {}", args[1]);
        assert!(args[1].contains("4000"), "got {}", args[1]);
    }

    #[tokio::test]
    async fn create_database_rejects_throughput_below_the_minimum() {
        let (app, api) = app_with(FakeCosmosApi::new());

        let err = create_database(
            app.handle().clone(),
            CreateDatabaseRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                throughput: Some(ThroughputConfig::Manual { rus: 100 }),
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        // Nothing is created when the throughput is invalid — otherwise the user
        // ends up with a database they did not ask for and an error toast.
        assert_eq!(api.call_count("create_database"), 0);
    }

    #[tokio::test]
    async fn create_container_rejects_throughput_off_the_allowed_step() {
        let (app, api) = app_with(FakeCosmosApi::new());

        let err = create_container(
            app.handle().clone(),
            CreateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                partition_key_paths: vec!["/pk".to_string()],
                throughput: Some(ThroughputConfig::Autoscale { max_rus: 4500 }),
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        assert_eq!(api.call_count("create_container"), 0);
    }

    #[tokio::test]
    async fn create_container_requires_a_partition_key() {
        let (app, api) = app_with(FakeCosmosApi::new());

        let err = create_container(
            app.handle().clone(),
            CreateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                partition_key_paths: vec![],
                throughput: None,
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        assert_eq!(api.call_count("create_container"), 0);
    }

    #[tokio::test]
    async fn create_container_forwards_the_definition() {
        let (app, api) = app_with(FakeCosmosApi::new());

        create_container(
            app.handle().clone(),
            CreateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                partition_key_paths: vec!["/tenantId".to_string()],
                throughput: None,
            },
        )
        .await
        .expect("create should succeed");

        assert_eq!(
            api.args_for("create_container"),
            Some(vec!["orders".to_string(), "items".to_string()])
        );
    }

    #[tokio::test]
    async fn delete_database_resource_forwards_the_name() {
        let (app, api) = app_with(FakeCosmosApi::new());

        delete_database_resource(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
        )
        .await
        .expect("delete should succeed");

        assert_eq!(
            api.args_for("delete_database"),
            Some(vec!["orders".to_string()])
        );
    }

    #[tokio::test]
    async fn delete_container_resource_forwards_both_names() {
        let (app, api) = app_with(FakeCosmosApi::new());

        delete_container_resource(
            app.handle().clone(),
            ContainerIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
            },
        )
        .await
        .expect("delete should succeed");

        assert_eq!(
            api.args_for("delete_container"),
            Some(vec!["orders".to_string(), "items".to_string()])
        );
    }

    #[tokio::test]
    async fn save_document_upserts_then_reads_back_the_stored_version() {
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_document(json!({ "id": "doc-1", "_ts": 42 })),
        );

        let saved = save_document(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
            "items".to_string(),
            json!({ "id": "doc-1" }),
            "tenant-a".to_string(),
        )
        .await
        .expect("save should succeed");

        // The server-updated version is returned, not the submitted document.
        assert_eq!(saved["_ts"], 42);
        assert_eq!(api.call_count("upsert_document"), 1);
        assert_eq!(api.call_count("read_document"), 1);
    }

    #[tokio::test]
    async fn save_document_requires_an_id() {
        let (app, api) = app_with(
            FakeCosmosApi::new().with_container_json(container_json("items", &["/tenantId"])),
        );

        let err = save_document(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
            "items".to_string(),
            json!({ "no_id": true }),
            "tenant-a".to_string(),
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        assert_eq!(api.call_count("upsert_document"), 0);
    }

    #[tokio::test]
    async fn save_document_refuses_a_container_with_an_encryption_policy() {
        // Cosmonaut can read encrypted containers but must not rewrite them.
        let mut encrypted = container_json("items", &["/tenantId"]);
        encrypted["clientEncryptionPolicy"] = json!({
            "includedPaths": [{
                "path": "/ssn",
                "clientEncryptionKeyId": "cek1",
                "encryptionType": "Deterministic",
                "encryptionAlgorithm": "AEAD_AES_256_CBC_HMAC_SHA256"
            }],
            "policyFormatVersion": 2
        });
        let (app, api) = app_with(FakeCosmosApi::new().with_container_json(encrypted));

        let err = save_document(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
            "items".to_string(),
            json!({ "id": "doc-1" }),
            "tenant-a".to_string(),
        )
        .await
        .expect_err("must refuse");

        assert!(err.to_string().contains("client-side encryption"));
        assert_eq!(api.call_count("upsert_document"), 0);
    }

    #[tokio::test]
    async fn update_document_replaces_then_reads_back() {
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_document(json!({ "id": "doc-1", "_etag": "new" })),
        );

        let updated = update_document(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
            "items".to_string(),
            json!({ "id": "doc-1" }),
            "tenant-a".to_string(),
        )
        .await
        .expect("update should succeed");

        assert_eq!(updated["_etag"], "new");
        // Strict update path: replace, never upsert.
        assert_eq!(api.call_count("replace_document"), 1);
        assert_eq!(api.call_count("upsert_document"), 0);
    }

    #[tokio::test]
    async fn update_document_propagates_a_missing_document() {
        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_replace_result(Err(AppError::Cosmos("404: NotFound".to_string()))),
        );

        let err = update_document(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
            "items".to_string(),
            json!({ "id": "doc-1" }),
            "tenant-a".to_string(),
        )
        .await
        .expect_err("must fail");

        assert!(err.to_string().contains("404"));
    }

    /// Writes `documents` to a fresh export-shaped file and returns a request importing it.
    fn import_file_request(
        connection_id: &str,
        database: &str,
        container: &str,
        documents: Vec<serde_json::Value>,
    ) -> ImportFromFileRequest {
        let dir = std::env::temp_dir().join(format!("cosmonaut-import-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("import.json");
        std::fs::write(&path, json!({ "documents": documents }).to_string()).unwrap();
        ImportFromFileRequest {
            connection_id: connection_id.to_string(),
            database: database.to_string(),
            container: container.to_string(),
            file_path: path.to_string_lossy().into_owned(),
            partition_key_path: "/tenantId".to_string(),
        }
    }

    #[tokio::test]
    async fn import_from_file_counts_successes_failures_and_charge() {
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_upsert_charge(Some(2.0))
                .with_upsert_error_for("bad", AppError::Cosmos("409: Conflict".to_string())),
        );

        let result = import_from_file(
            app.handle().clone(),
            import_file_request(
                "conn-1",
                "orders",
                "items",
                vec![
                    json!({ "id": "good-1", "tenantId": "a" }),
                    json!({ "id": "bad", "tenantId": "a" }),
                    json!({ "id": "good-2", "tenantId": "a" }),
                ],
            ),
        )
        .await
        .expect("import should report per-document outcomes");

        assert_eq!(result.imported_count, 2);
        assert_eq!(result.failed_count, 1);
        assert_eq!(result.request_charge, 4.0);
        assert!(result.errors[0].contains("bad"));
        assert_eq!(api.call_count("upsert_document"), 3);
    }

    #[tokio::test]
    async fn cancelling_an_import_stops_it_at_the_next_document() {
        let (app, api) = app_with(FakeCosmosApi::new().with_upsert_charge(Some(1.0)));
        let handle = app.handle().clone();
        let ident = ContainerIdentifier {
            connection_id: "conn-1".to_string(),
            database: "orders".to_string(),
            container: "items".to_string(),
        };

        // Cancel from inside the first upsert, so the loop sees the flag before
        // it reaches the second document.
        let cancel_handle = handle.clone();
        let cancel_ident = ident.clone();
        api.clone().with_upsert_hook(move |document_id| {
            if document_id == "doc-1" {
                let registry = jobs(&cancel_handle);
                assert!(registry.cancel(&jobs::job_key(
                    &cancel_ident.connection_id,
                    &cancel_ident.database,
                    &cancel_ident.container,
                )));
            }
        });

        let result = import_from_file(
            handle,
            import_file_request(
                &ident.connection_id,
                &ident.database,
                &ident.container,
                (1..=5)
                    .map(|n| json!({ "id": format!("doc-{n}"), "tenantId": "a" }))
                    .collect(),
            ),
        )
        .await
        .expect("a cancelled import still reports what it wrote");

        assert!(result.aborted);
        assert_eq!(result.imported_count, 1);
        assert_eq!(api.call_count("upsert_document"), 1);
    }

    #[tokio::test]
    async fn cancelling_when_nothing_is_running_reports_no_job() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let cancelled = cancel_container_job(
            app.handle().clone(),
            ContainerIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
            },
        )
        .await
        .expect("cancel is not an error when idle");

        assert!(!cancelled);
    }

    #[tokio::test]
    async fn a_finished_import_leaves_no_cancellation_behind() {
        let (app, _) = app_with(FakeCosmosApi::new().with_upsert_charge(Some(1.0)));
        let handle = app.handle().clone();

        let result = import_from_file(
            handle.clone(),
            import_file_request(
                "conn-1",
                "orders",
                "items",
                vec![json!({ "id": "doc-1", "tenantId": "a" })],
            ),
        )
        .await
        .expect("import should succeed");

        assert!(!result.aborted);
        assert!(!jobs(&handle).is_cancelled(&jobs::job_key("conn-1", "orders", "items")));
    }

    #[tokio::test]
    async fn get_container_settings_reports_partition_key_and_throughput() {
        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_container_throughput(Some(ThroughputConfig::Manual { rus: 400 })),
        );

        let settings = get_container_settings(
            app.handle().clone(),
            ContainerIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
            },
        )
        .await
        .expect("settings should load");

        assert_eq!(settings.partition_key_paths, vec!["/tenantId"]);
        assert_eq!(settings.id, "items");
    }

    #[tokio::test]
    async fn get_container_indexing_policy_extracts_the_policy_block() {
        let (app, _) = app_with(
            FakeCosmosApi::new().with_container_json(container_json("items", &["/tenantId"])),
        );

        let snapshot = get_container_indexing_policy(
            app.handle().clone(),
            ContainerIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
            },
        )
        .await
        .expect("policy should load");

        assert_eq!(snapshot.indexing_policy["indexingMode"], "consistent");
    }

    #[tokio::test]
    async fn apply_container_indexing_policy_sends_the_new_policy() {
        let (app, api) = app_with(
            FakeCosmosApi::new().with_container_json(container_json("items", &["/tenantId"])),
        );
        let new_policy = json!({ "indexingMode": "none" });

        apply_container_indexing_policy(
            app.handle().clone(),
            ApplyIndexingPolicyRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                indexing_policy: new_policy.clone(),
            },
        )
        .await
        .expect("apply should succeed");

        let args = api.args_for("replace_container_indexing_policy").unwrap();
        assert_eq!(args[1], "items");
        assert!(args[2].contains("none"));
    }

    #[tokio::test]
    async fn get_container_settings_reads_ttl_partition_key_and_geospatial() {
        let mut container = container_json("items", &["/tenantId", "/userId"]);
        container["defaultTtl"] = json!(3600);
        container["partitionKey"]["kind"] = json!("MultiHash");
        container["partitionKey"]["version"] = json!(2);
        container["geospatialConfig"] = json!({ "type": "Geometry" });
        let (app, _) = app_with(FakeCosmosApi::new().with_container_json(container));

        let settings = get_container_settings(
            app.handle().clone(),
            ContainerIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
            },
        )
        .await
        .expect("read should succeed");

        assert_eq!(settings.default_ttl, Some(3600));
        assert_eq!(settings.partition_key_kind.as_deref(), Some("MultiHash"));
        assert_eq!(settings.partition_key_version, Some(2));
        assert_eq!(settings.geospatial_type, GeospatialType::Geometry);
        assert_eq!(settings.partition_key_paths.len(), 2);
    }

    #[tokio::test]
    async fn get_container_settings_defaults_geospatial_to_geography() {
        let (app, _) = app_with(
            FakeCosmosApi::new().with_container_json(container_json("items", &["/tenantId"])),
        );

        let settings = get_container_settings(
            app.handle().clone(),
            ContainerIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
            },
        )
        .await
        .expect("read should succeed");

        assert_eq!(settings.geospatial_type, GeospatialType::Geography);
        assert!(settings.default_ttl.is_none());
    }

    #[tokio::test]
    async fn update_container_settings_forwards_ttl_and_geospatial() {
        let (app, api) = app_with(
            FakeCosmosApi::new().with_container_json(container_json("items", &["/tenantId"])),
        );

        let settings = update_container_settings(
            app.handle().clone(),
            UpdateContainerSettingsRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                default_ttl: Some(86400),
                geospatial_type: GeospatialType::Geometry,
            },
        )
        .await
        .expect("update should succeed");

        let args = api.args_for("replace_container_settings").unwrap();
        assert_eq!(args[1], "items");
        assert_eq!(args[2], "Some(86400)");
        assert_eq!(args[3], "Geometry");
        // The response is projected back so the dialog reflects what was stored.
        assert_eq!(settings.default_ttl, Some(86400));
        assert_eq!(settings.geospatial_type, GeospatialType::Geometry);
    }

    #[tokio::test]
    async fn update_container_settings_turns_the_ttl_off() {
        let mut container = container_json("items", &["/tenantId"]);
        container["defaultTtl"] = json!(3600);
        let (app, api) = app_with(FakeCosmosApi::new().with_container_json(container));

        let settings = update_container_settings(
            app.handle().clone(),
            UpdateContainerSettingsRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                default_ttl: None,
                geospatial_type: GeospatialType::Geography,
            },
        )
        .await
        .expect("update should succeed");

        assert_eq!(
            api.args_for("replace_container_settings").unwrap()[2],
            "None"
        );
        assert!(settings.default_ttl.is_none());
    }

    #[tokio::test]
    async fn update_container_settings_rejects_a_zero_ttl() {
        let (app, api) = app_with(
            FakeCosmosApi::new().with_container_json(container_json("items", &["/tenantId"])),
        );

        let err = update_container_settings(
            app.handle().clone(),
            UpdateContainerSettingsRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                default_ttl: Some(0),
                geospatial_type: GeospatialType::Geography,
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        // Rejected before the container is even read, so nothing can be clobbered.
        assert_eq!(api.call_count("get_container"), 0);
        assert_eq!(api.call_count("replace_container_settings"), 0);
    }

    #[tokio::test]
    async fn review_database_configuration_summarises_throughput_sources() {
        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_database_json(json!({ "id": "orders", "_rid": "db-rid" }))
                .with_resource_throughput(Some(ThroughputConfig::Manual { rus: 400 }))
                .with_containers(vec![ContainerInfo {
                    id: "items".to_string(),
                    partition_key_paths: vec!["/tenantId".to_string()],
                    client_encryption_policy: None,
                }])
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_container_throughput(None),
        );

        let review = review_database_configuration(
            app.handle().clone(),
            "conn-1".to_string(),
            "orders".to_string(),
        )
        .await
        .expect("review should succeed");

        assert_eq!(review.container_count, 1);
        // No dedicated container offer, so it inherits the database offer.
        assert_eq!(review.shared_throughput_container_count, 1);
        assert_eq!(review.dedicated_throughput_container_count, 0);
    }

    #[tokio::test]
    async fn get_decrypted_document_preview_requires_a_decryption_profile() {
        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_document(json!({ "id": "doc-1" })),
        );

        let err = get_decrypted_document_preview(
            app.handle().clone(),
            DocumentIdentifier {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                document_id: "doc-1".to_string(),
                partition_key_value: "tenant-a".to_string(),
            },
        )
        .await
        .expect_err("must require a configured key");

        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn connection_crud_round_trips_through_the_store() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let saved = save_connection(
            app.handle().clone(),
            "Second".to_string(),
            "https://second.documents.azure.com:443/".to_string(),
            "c2Vjb25kLWtleQ==".to_string(),
            None,
            None,
            None,
        )
        .await
        .expect("save should succeed");

        assert_eq!(saved.auth_mode, AuthMode::Key);

        let listed = list_connections(app.handle().clone())
            .await
            .expect("list should succeed");
        assert!(listed.iter().any(|c| c.id == saved.id));

        delete_connection(app.handle().clone(), saved.id.clone())
            .await
            .expect("delete should succeed");

        let remaining = list_connections(app.handle().clone()).await.unwrap();
        assert!(!remaining.iter().any(|c| c.id == saved.id));
    }

    #[tokio::test]
    async fn managed_state_is_registered_under_the_types_the_commands_look_up() {
        // Tauri answers a lookup for an unmanaged type by panicking inside the
        // command, which the frontend never sees as an error — the call simply
        // never returns. Both lookups here panic if the registration drifts.
        let (app, _) = app_with(FakeCosmosApi::new());

        let _api = cosmos_api(app.handle());
        let _cache = client_cache(app.handle());
    }

    #[tokio::test]
    async fn save_connection_rejects_a_blank_name_or_endpoint() {
        let (app, _) = app_with(FakeCosmosApi::new());

        for (name, endpoint) in [("  ", "https://a.documents.azure.com"), ("Name", "  ")] {
            let err = save_connection(
                app.handle().clone(),
                name.to_string(),
                endpoint.to_string(),
                "a2V5".to_string(),
                None,
                None,
                None,
            )
            .await
            .expect_err("must reject");
            assert!(matches!(err, AppError::InvalidInput(_)));
        }
    }

    #[tokio::test]
    async fn save_connection_requires_a_key_for_a_new_key_auth_connection() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let err = save_connection(
            app.handle().clone(),
            "New".to_string(),
            "https://new.documents.azure.com:443/".to_string(),
            String::new(),
            Some(AuthMode::Key),
            None,
            None,
        )
        .await
        .expect_err("must reject");

        assert!(err.to_string().contains("Account key is required"));
    }

    #[tokio::test]
    async fn save_connection_keeps_the_stored_key_when_editing_without_one() {
        let (app, _) = app_with(FakeCosmosApi::new());

        save_connection(
            app.handle().clone(),
            "Renamed".to_string(),
            "https://acct.documents.azure.com:443/".to_string(),
            String::new(),
            Some(AuthMode::Key),
            None,
            Some("conn-1".to_string()),
        )
        .await
        .expect("edit should succeed");

        let stored = crate::store::get_connection(app.handle(), "conn-1").unwrap();
        assert_eq!(stored.name, "Renamed");
        // A blank key means "keep what is stored", not "erase it".
        assert_eq!(stored.key, "dGVzdC1rZXk=");
    }

    #[tokio::test]
    async fn save_connection_drops_the_key_when_switching_to_entra_id() {
        let (app, _) = app_with(FakeCosmosApi::new());

        save_connection(
            app.handle().clone(),
            "RBAC".to_string(),
            "https://acct.documents.azure.com:443/".to_string(),
            String::new(),
            Some(AuthMode::EntraId),
            None,
            Some("conn-1".to_string()),
        )
        .await
        .expect("switch should succeed");

        let stored = crate::store::get_connection(app.handle(), "conn-1").unwrap();
        assert_eq!(stored.auth_mode, AuthMode::EntraId);
        // A leftover key must not survive the switch.
        assert!(stored.key.is_empty());
    }

    #[tokio::test]
    async fn saved_queries_round_trip() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let saved = save_saved_query(
            app.handle().clone(),
            SavedQueryRequest {
                id: None,
                name: "Recent orders".to_string(),
                query: "SELECT * FROM c".to_string(),
                connection_id: "conn-1".to_string(),
                database: Some("orders".to_string()),
                container: Some("items".to_string()),
            },
        )
        .await
        .expect("save should succeed");

        let listed = list_saved_queries(app.handle().clone(), "conn-1".to_string())
            .await
            .expect("list should succeed");
        assert_eq!(listed.len(), 1);

        delete_saved_query(app.handle().clone(), saved.id.clone())
            .await
            .expect("delete should succeed");

        let remaining = list_saved_queries(app.handle().clone(), "conn-1".to_string())
            .await
            .unwrap();
        assert!(remaining.is_empty());
    }

    #[tokio::test]
    async fn save_saved_query_rejects_a_half_specified_scope() {
        let (app, _) = app_with(FakeCosmosApi::new());

        // A saved query is scoped either to a whole connection or to one
        // collection; naming a database without a container is neither.
        let err = save_saved_query(
            app.handle().clone(),
            SavedQueryRequest {
                id: None,
                name: "Half scoped".to_string(),
                query: "SELECT 1".to_string(),
                connection_id: "conn-1".to_string(),
                database: Some("orders".to_string()),
                container: None,
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn save_saved_query_accepts_a_connection_wide_scope() {
        let (app, _) = app_with(FakeCosmosApi::new());

        save_saved_query(
            app.handle().clone(),
            SavedQueryRequest {
                id: None,
                name: "Connection wide".to_string(),
                query: "SELECT 1".to_string(),
                connection_id: "conn-1".to_string(),
                database: None,
                container: None,
            },
        )
        .await
        .expect("connection-wide scope is valid");
    }

    #[tokio::test]
    async fn export_container_to_file_writes_documents_and_metadata() {
        let dir = std::env::temp_dir().join(format!("cosmonaut-export-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("export.json");

        let (app, _) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_documents(vec![json!({ "id": "a" }), json!({ "id": "b" })]),
        );

        let result = export_container_to_file(
            app.handle().clone(),
            ExportToFileRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                file_path: path.to_string_lossy().to_string(),
            },
        )
        .await
        .expect("export should succeed");

        assert_eq!(result.document_count, 2);
        assert!(result.file_size_bytes > 0);

        let written: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
        assert_eq!(written["documents"].as_array().unwrap().len(), 2);
        assert_eq!(written["metadata"]["document_count"], 2);
        assert_eq!(written["metadata"]["partition_key_paths"][0], "/tenantId");

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn export_container_to_file_reports_an_unwritable_path() {
        let (app, _) = app_with(
            FakeCosmosApi::new().with_container_json(container_json("items", &["/tenantId"])),
        );

        let err = export_container_to_file(
            app.handle().clone(),
            ExportToFileRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                file_path: "/nonexistent-dir/export.json".to_string(),
            },
        )
        .await
        .expect_err("must fail");

        assert!(err.to_string().contains("Failed to create file"));
    }

    #[tokio::test]
    async fn import_from_file_loads_an_exported_document_set() {
        let dir = std::env::temp_dir().join(format!("cosmonaut-import-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("import.json");
        std::fs::write(
            &path,
            serde_json::to_string(&json!({
                "documents": [
                    { "id": "a", "tenantId": "t1" },
                    { "id": "b", "tenantId": "t1" }
                ],
                "metadata": { "partition_key_paths": ["/tenantId"] }
            }))
            .unwrap(),
        )
        .unwrap();

        let (app, api) = app_with(FakeCosmosApi::new().with_upsert_charge(Some(1.0)));

        let result = import_from_file(
            app.handle().clone(),
            ImportFromFileRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                file_path: path.to_string_lossy().to_string(),
                partition_key_path: "/tenantId".to_string(),
            },
        )
        .await
        .expect("import should succeed");

        assert_eq!(result.imported_count, 2);
        assert_eq!(result.failed_count, 0);
        assert_eq!(api.call_count("upsert_document"), 2);

        std::fs::remove_dir_all(&dir).ok();
    }

    #[tokio::test]
    async fn import_from_file_reports_a_missing_file() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let err = import_from_file(
            app.handle().clone(),
            ImportFromFileRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                file_path: "/nonexistent-dir/import.json".to_string(),
                partition_key_path: "/tenantId".to_string(),
            },
        )
        .await
        .expect_err("must fail");

        assert!(err.to_string().contains("Failed to open file"));
    }

    #[tokio::test]
    async fn get_usage_metrics_flattens_the_monitor_response() {
        let (app, api) = app_with(FakeCosmosApi::new().with_monitor_metrics(json!({
            "value": [{
                "name": { "localizedValue": "Total Request Units" },
                "unit": "Count",
                "timeseries": [{
                    "metadatavalues": [],
                    "data": [{ "timeStamp": "2026-01-01T00:00:00Z", "total": 12.0 }]
                }]
            }]
        })));
        let mut profile = test_connection_profile();
        profile.azure_resource = Some(CosmosAzureResource {
            id: "/subscriptions/s/resourceGroups/rg/providers/Microsoft.DocumentDB/databaseAccounts/acct".to_string(),
            account_name: "acct".to_string(),
            resource_group: "rg".to_string(),
            subscription_id: Some("s".to_string()),
        });
        crate::store::save_connection(app.handle(), profile).unwrap();

        let response = get_usage_metrics(
            app.handle().clone(),
            UsageMetricsRequest {
                connection_id: "conn-1".to_string(),
                database: None,
                container: None,
                timespan: "PT1H".to_string(),
                interval: "PT5M".to_string(),
                metrics: vec![],
            },
        )
        .await
        .expect("metrics should load");

        assert_eq!(response.points.len(), 1);
        assert_eq!(response.points[0].total, Some(12.0));
        // The default metric set is requested when none is specified.
        let args = api.args_for("fetch_azure_monitor_metrics").unwrap();
        assert!(args.iter().any(|a| a.contains("TotalRequestUnits")));
    }

    /// A `metricDefinitions` response shaped like the one Cosmos DB returns:
    /// `TotalRequests` has no maximum, and `TotalRequestsPreview` is absent.
    fn metric_definitions() -> serde_json::Value {
        json!({
            "value": [
                {
                    "name": { "value": "TotalRequests" },
                    "primaryAggregationType": "Count",
                    "supportedAggregationTypes": ["None", "Count", "Total"]
                },
                {
                    "name": { "value": "TotalRequestUnits" },
                    "primaryAggregationType": "Total",
                    "supportedAggregationTypes": ["None", "Total", "Average", "Maximum"]
                },
                {
                    "name": { "value": "NormalizedRUConsumption" },
                    "primaryAggregationType": "Maximum",
                    "supportedAggregationTypes": ["None", "Maximum", "Average"]
                },
                {
                    "name": { "value": "DataUsage" },
                    "primaryAggregationType": "Total",
                    "supportedAggregationTypes": ["None", "Total", "Average", "Maximum"]
                },
                {
                    "name": { "value": "IndexUsage" },
                    "primaryAggregationType": "Total",
                    "supportedAggregationTypes": ["None", "Total", "Average", "Maximum"]
                }
            ]
        })
    }

    fn aggregation_arg(args: &[String]) -> String {
        args.iter()
            .find_map(|arg| arg.strip_prefix("aggregation="))
            .expect("every metrics request carries an aggregation")
            .to_string()
    }

    fn metricnames_arg(args: &[String]) -> String {
        args.iter()
            .find_map(|arg| arg.strip_prefix("metricnames="))
            .expect("every metrics request names its metrics")
            .to_string()
    }

    #[tokio::test]
    async fn get_usage_metrics_asks_only_for_what_the_account_publishes() {
        // Asking TotalRequests for a maximum is a 501 that takes the whole
        // request with it, so the request charts read zero while the storage
        // charts beside them work. The aggregation list is now the intersection
        // of what every requested metric supports.
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_monitor_metrics(json!({ "value": [] }))
                .with_monitor_metric_definitions(metric_definitions()),
        );
        save_profile_with_azure_resource(app.handle());

        get_usage_metrics(
            app.handle().clone(),
            UsageMetricsRequest {
                connection_id: "conn-1".to_string(),
                database: None,
                container: None,
                timespan: "PT1H".to_string(),
                interval: "PT5M".to_string(),
                metrics: vec![
                    "TotalRequests".to_string(),
                    "TotalRequestsPreview".to_string(),
                    "DataUsage".to_string(),
                ],
            },
        )
        .await
        .expect("metrics should load");

        // TotalRequests has no average or maximum and DataUsage has no count,
        // so there is no aggregation list that serves both: they go in separate
        // requests rather than one request that 501s.
        let requests: Vec<Vec<String>> = api
            .calls()
            .into_iter()
            .filter(|call| call.operation == "fetch_azure_monitor_metrics")
            .map(|call| call.args)
            .collect();
        assert_eq!(requests.len(), 2);
        assert_eq!(metricnames_arg(&requests[0]), "TotalRequests");
        assert_eq!(aggregation_arg(&requests[0]), "Total,Count");
        assert_eq!(metricnames_arg(&requests[1]), "DataUsage");
        assert_eq!(aggregation_arg(&requests[1]), "Total,Average,Maximum");
        // TotalRequestsPreview does not exist on this account; naming it would
        // fail the request for the metrics that do.
        assert!(requests
            .iter()
            .all(|args| !metricnames_arg(args).contains("Preview")));
    }

    #[tokio::test]
    async fn get_usage_metrics_still_reads_when_the_definitions_are_unavailable() {
        // The definitions call needs the same permissions as the metrics call,
        // but if it fails on its own the read should degrade to the old
        // behaviour rather than filtering every metric away.
        let (app, api) =
            app_with(FakeCosmosApi::new().with_monitor_metrics(json!({ "value": [] })));
        save_profile_with_azure_resource(app.handle());

        get_usage_metrics(
            app.handle().clone(),
            UsageMetricsRequest {
                connection_id: "conn-1".to_string(),
                database: None,
                container: None,
                timespan: "PT1H".to_string(),
                interval: "PT5M".to_string(),
                metrics: vec!["TotalRequests".to_string()],
            },
        )
        .await
        .expect("metrics should load");

        // No aggregation at all: Azure reads that as "the primary one", which
        // every metric has. Guessing a list is what produced the 501.
        let args = api.args_for("fetch_azure_monitor_metrics").unwrap();
        assert_eq!(metricnames_arg(&args), "TotalRequests");
        assert!(args.iter().all(|arg| !arg.starts_with("aggregation=")));
    }

    #[tokio::test]
    async fn get_account_dashboard_skips_panels_the_account_cannot_answer() {
        let (app, _api) = app_with(
            FakeCosmosApi::new()
                .with_monitor_metrics(json!({ "value": [] }))
                .with_monitor_metric_definitions(metric_definitions()),
        );
        save_profile_with_azure_resource(app.handle());

        let dashboard = get_account_dashboard(
            app.handle().clone(),
            AccountDashboardRequest {
                connection_id: "conn-1".to_string(),
                timespan: "PT24H".to_string(),
                interval: "PT1H".to_string(),
            },
        )
        .await
        .expect("dashboard should build");

        // Latency and availability are absent from these definitions.
        assert!(dashboard
            .degraded
            .iter()
            .any(|note| note.contains("Server-side Latency is not published")));
        assert!(dashboard
            .degraded
            .iter()
            .any(|note| note.contains("Service Availability is not published")));
        assert!(dashboard.panels.iter().any(|panel| panel.id == "requests"));
    }

    #[tokio::test]
    async fn a_metric_error_inside_a_successful_response_is_reported() {
        // Azure answers 200 with an empty series and an errorMessage on the
        // metric. Read as data, that is a chart of zero.
        let (app, _api) = app_with(
            FakeCosmosApi::new()
                .with_monitor_metric_definitions(metric_definitions())
                .with_monitor_metrics(json!({
                    "value": [{
                        "name": { "value": "TotalRequests" },
                        "timeseries": [],
                        "errorMessage": "Sampling type is not found. SamplingType:Max.",
                        "errorCode": "InvalidSamplingType"
                    }]
                })),
        );
        save_profile_with_azure_resource(app.handle());

        let report = analyze_cluster_load(
            app.handle().clone(),
            ClusterLoadRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: None,
                timespan: "PT1H".to_string(),
                interval: "PT5M".to_string(),
            },
        )
        .await
        .expect("report should build");

        assert!(report
            .degraded
            .iter()
            .any(|note| note.contains("Sampling type is not found")));
    }

    #[tokio::test]
    async fn get_usage_metrics_rejects_an_unsupported_timespan() {
        let (app, api) = app_with(FakeCosmosApi::new());
        let mut profile = test_connection_profile();
        profile.azure_resource = Some(CosmosAzureResource {
            id: "/subscriptions/s/resourceGroups/rg/providers/Microsoft.DocumentDB/databaseAccounts/acct".to_string(),
            account_name: "acct".to_string(),
            resource_group: "rg".to_string(),
            subscription_id: Some("s".to_string()),
        });
        crate::store::save_connection(app.handle(), profile).unwrap();

        let err = get_usage_metrics(
            app.handle().clone(),
            UsageMetricsRequest {
                connection_id: "conn-1".to_string(),
                database: None,
                container: None,
                timespan: "P99Y".to_string(),
                interval: "PT5M".to_string(),
                metrics: vec![],
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        assert_eq!(api.call_count("fetch_azure_monitor_metrics"), 0);
    }

    /// A connection whose ARM resource is already known, so the advisor does not
    /// reach for the Azure CLI.
    fn save_profile_with_azure_resource<R: Runtime>(app: &AppHandle<R>) {
        let mut profile = test_connection_profile();
        profile.azure_resource = Some(CosmosAzureResource {
            id: "/subscriptions/s/resourceGroups/rg/providers/Microsoft.DocumentDB/databaseAccounts/acct".to_string(),
            account_name: "acct".to_string(),
            resource_group: "rg".to_string(),
            subscription_id: Some("s".to_string()),
        });
        crate::store::save_connection(app, profile).unwrap();
    }

    fn monitor_response(metric: &str, points: serde_json::Value) -> serde_json::Value {
        json!({
            "value": [{
                "name": { "value": metric },
                "unit": "Count",
                "timeseries": [{ "metadatavalues": [], "data": points }]
            }]
        })
    }

    #[tokio::test]
    async fn get_account_dashboard_reads_one_panel_per_question() {
        let (app, api) = app_with(FakeCosmosApi::new().with_monitor_metrics(json!({
            "value": [{
                "name": { "value": "TotalRequests" },
                "unit": "Count",
                "timeseries": [{
                    "metadatavalues": [
                        { "name": { "value": "StatusCode" }, "value": "429" },
                        { "name": { "value": "CollectionName" }, "value": "items" }
                    ],
                    "data": [{ "timeStamp": "2026-07-30T10:00:00Z", "total": 39.0 }]
                }]
            }]
        })));
        save_profile_with_azure_resource(app.handle());

        let dashboard = get_account_dashboard(
            app.handle().clone(),
            AccountDashboardRequest {
                connection_id: "conn-1".to_string(),
                timespan: "PT24H".to_string(),
                interval: "PT5M".to_string(),
            },
        )
        .await
        .expect("dashboard should build");

        let calls: Vec<Vec<String>> = api
            .calls()
            .into_iter()
            .filter(|call| call.operation == "fetch_azure_monitor_metrics")
            .map(|call| call.args)
            .collect();
        assert_eq!(calls.len(), crate::dashboard::PANELS.len());
        assert_eq!(dashboard.panels.len(), crate::dashboard::PANELS.len());
        assert!(dashboard.degraded.is_empty());

        let throttled = calls
            .iter()
            .find(|args| args.iter().any(|arg| arg.contains("StatusCode eq '429'")))
            .expect("the throttled panel filters to 429s");
        assert!(throttled
            .iter()
            .any(|arg| arg.contains("CollectionName eq '*'")));

        // Service availability is published hourly; the five-minute interval the
        // rest of the dashboard asked for would be a 400 for that one metric.
        let availability = calls
            .iter()
            .find(|args| args.iter().any(|arg| arg.contains("ServiceAvailability")))
            .expect("the availability panel is requested");
        assert!(availability
            .iter()
            .any(|arg| arg == "interval=PT1H" || arg.contains("interval=PT1H")));
        assert!(calls
            .iter()
            .any(|args| args.iter().any(|arg| arg.contains("interval=PT5M"))));
    }

    #[tokio::test]
    async fn get_account_dashboard_keeps_the_panels_it_could_read() {
        // A panel is one request, so an account that does not publish a metric
        // loses that panel and says so, rather than losing the dashboard.
        let (app, _api) = app_with(FakeCosmosApi::new());
        save_profile_with_azure_resource(app.handle());

        let dashboard = get_account_dashboard(
            app.handle().clone(),
            AccountDashboardRequest {
                connection_id: "conn-1".to_string(),
                timespan: "PT24H".to_string(),
                interval: "PT1H".to_string(),
            },
        )
        .await
        .expect("a dashboard with no readable panel is still a dashboard");

        assert!(dashboard.panels.is_empty());
        assert_eq!(dashboard.degraded.len(), crate::dashboard::PANELS.len());
        assert_eq!(dashboard.account_name, "acct");
    }

    #[tokio::test]
    async fn analyze_cluster_load_asks_for_the_dimension_splits_it_reasons_over() {
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_monitor_metrics(monitor_response(
                    "TotalRequestUnits",
                    json!([{ "timeStamp": "2026-07-29T10:00:00Z", "total": 3000.0 }]),
                ))
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_container_throughput(Some(ThroughputConfig::Manual { rus: 40_000 })),
        );
        save_profile_with_azure_resource(app.handle());

        let report = analyze_cluster_load(
            app.handle().clone(),
            ClusterLoadRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: Some("items".to_string()),
                timespan: "PT1H".to_string(),
                interval: "PT5M".to_string(),
            },
        )
        .await
        .expect("report should build");

        // Gauges first, then request counts split by status and operation. The
        // split is the whole reason this command exists rather than reusing
        // get_usage_metrics.
        let monitor_calls: Vec<Vec<String>> = api
            .calls()
            .into_iter()
            .filter(|call| call.operation == "fetch_azure_monitor_metrics")
            .map(|call| call.args)
            .collect();
        assert_eq!(monitor_calls.len(), 2);
        assert!(monitor_calls[0]
            .iter()
            .any(|arg| arg.contains("NormalizedRUConsumption")));
        assert!(monitor_calls[0]
            .iter()
            .all(|arg| !arg.contains("StatusCode")));
        assert!(monitor_calls[1]
            .iter()
            .any(|arg| arg.contains("StatusCode eq '*' and OperationType eq '*'")));
        assert!(monitor_calls[1]
            .iter()
            .any(|arg| arg.contains("CollectionName eq 'items'")));

        assert_eq!(report.scope, "orders / items");
        assert_eq!(
            report.summary.throughput,
            Some(ThroughputConfig::Manual { rus: 40_000 })
        );
        assert!(report.degraded.is_empty());
    }

    #[tokio::test]
    async fn analyze_cluster_load_reports_what_it_could_not_read() {
        // Every monitor call fails the same way here, so the scope metrics are
        // gone too — but the command still answers, saying what is missing.
        let (app, _api) = app_with(
            FakeCosmosApi::new()
                .with_monitor_metrics(monitor_response("TotalRequestUnits", json!([])))
                .with_container_json_error(AppError::Connection("no container".to_string())),
        );
        save_profile_with_azure_resource(app.handle());

        let report = analyze_cluster_load(
            app.handle().clone(),
            ClusterLoadRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: Some("items".to_string()),
                timespan: "PT1H".to_string(),
                interval: "PT5M".to_string(),
            },
        )
        .await
        .expect("a partial read is still a report");

        assert!(report
            .degraded
            .iter()
            .any(|note| note.contains("indexing policy")));
        assert_eq!(report.findings[0].code, "no_data");
    }

    #[tokio::test]
    async fn analyze_cluster_load_falls_back_to_the_database_throughput() {
        let (app, _api) = app_with(
            FakeCosmosApi::new()
                .with_monitor_metrics(monitor_response(
                    "TotalRequestUnits",
                    json!([{ "timeStamp": "2026-07-29T10:00:00Z", "total": 60.0 }]),
                ))
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_container_throughput(None)
                .with_database_json(json!({ "id": "orders", "_rid": "db-rid" }))
                .with_resource_throughput(Some(ThroughputConfig::Autoscale { max_rus: 4000 })),
        );
        save_profile_with_azure_resource(app.handle());

        let report = analyze_cluster_load(
            app.handle().clone(),
            ClusterLoadRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: Some("items".to_string()),
                timespan: "PT1H".to_string(),
                interval: "PT5M".to_string(),
            },
        )
        .await
        .expect("report should build");

        // A container on shared throughput is measured against the database's
        // budget; reporting none would drop every capacity finding.
        assert_eq!(
            report.summary.provisioned_ru,
            Some(4000.0),
            "shared throughput should stand in for the container's own"
        );
    }

    #[tokio::test]
    async fn recreate_container_rebuilds_and_restores_documents() {
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_documents(vec![json!({ "id": "a", "tenantId": "t1" })])
                .with_upsert_charge(Some(1.0)),
        );

        let result = recreate_container(
            app.handle().clone(),
            RecreateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                restore_data: true,
            },
        )
        .await
        .expect("recreate should succeed");

        assert_eq!(result.imported_count, 1);
        // Drop-then-create, with the documents put back afterwards.
        let ops = api.operations();
        let delete_at = ops.iter().position(|o| o == "delete_container").unwrap();
        let create_at = ops.iter().position(|o| o == "create_container").unwrap();
        assert!(delete_at < create_at);
        assert_eq!(api.call_count("upsert_document"), 1);
        let _ = std::fs::remove_dir_all(app.path().app_data_dir().expect("data dir"));
    }

    /// Runs a recreate that restores two documents, and lists the backups left behind.
    async fn recreate_two_documents(
        configure: impl FnOnce(FakeCosmosApi) -> FakeCosmosApi,
    ) -> (CmdResult<ImportResult>, Vec<PathBuf>, FakeCosmosApi) {
        let (app, api) = app_with(configure(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_documents(vec![
                    json!({ "id": "a", "tenantId": "t1" }),
                    json!({ "id": "b", "tenantId": "t1" }),
                ]),
        ));
        let data_dir = app.path().app_data_dir().expect("data dir");

        let result = recreate_container(
            app.handle().clone(),
            RecreateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                restore_data: true,
            },
        )
        .await;

        let backups: Vec<PathBuf> = std::fs::read_dir(data_dir.join("backups"))
            .expect("backup folder")
            .map(|entry| entry.expect("entry").path())
            .collect();
        if backups.is_empty() {
            let _ = std::fs::remove_dir_all(&data_dir);
        }
        (result, backups, api)
    }

    /// Asserts that a backup holds both documents, then removes the test's data.
    fn assert_backup_is_complete(backup: &std::path::Path) {
        let content = std::fs::read_to_string(backup).expect("backup should be readable");
        let saved: serde_json::Value = serde_json::from_str(&content).expect("valid JSON");
        assert_eq!(saved["documents"].as_array().map(Vec::len), Some(2));
        let _ = std::fs::remove_dir_all(backup.parent().unwrap().parent().unwrap());
    }

    #[tokio::test]
    async fn recreate_container_removes_the_backup_once_everything_is_restored() {
        let (result, backups, _) = recreate_two_documents(|api| api).await;

        let result = result.expect("recreate should succeed");
        assert_eq!(result.imported_count, 2);
        assert_eq!(result.backup_path, None);
        assert!(backups.is_empty());
    }

    #[tokio::test]
    async fn recreate_container_keeps_the_backup_when_a_document_is_not_restored() {
        let (result, backups, _) = recreate_two_documents(|api| {
            api.with_upsert_error_for("b", AppError::Cosmos("429: Too many requests".to_string()))
        })
        .await;

        let result = result.expect("a partial restore still reports its counts");
        assert_eq!((result.imported_count, result.failed_count), (1, 1));
        assert_eq!(backups.len(), 1);
        assert_eq!(result.backup_path.as_deref(), backups[0].to_str());
        assert_backup_is_complete(&backups[0]);
    }

    #[tokio::test]
    async fn recreate_container_keeps_the_backup_when_the_container_cannot_be_created() {
        let (result, backups, _) = recreate_two_documents(|api| {
            api.with_create_container_result(Err(AppError::Cosmos("503".to_string())))
        })
        .await;

        let message = result.expect_err("create failed").to_string();
        assert_eq!(backups.len(), 1);
        assert!(message.contains(backups[0].to_str().unwrap()), "{message}");
        assert_backup_is_complete(&backups[0]);
    }

    #[tokio::test]
    async fn recreate_container_keeps_the_backup_when_the_delete_reports_an_error() {
        let (result, backups, api) = recreate_two_documents(|api| {
            api.with_delete_container_result(Err(AppError::Connection("timed out".to_string())))
        })
        .await;

        let message = result.expect_err("delete failed").to_string();
        assert!(message.starts_with("Connection error: timed out"));
        assert_eq!(api.call_count("create_container"), 0);
        assert_eq!(backups.len(), 1);
        assert_backup_is_complete(&backups[0]);
    }

    #[tokio::test]
    async fn recreate_container_leaves_the_container_alone_when_the_backup_fails() {
        let (result, backups, api) = recreate_two_documents(|api| {
            api.with_query_error(AppError::Cosmos("query failed".to_string()))
        })
        .await;

        assert!(result.is_err());
        assert_eq!(api.call_count("delete_container"), 0);
        assert!(backups.is_empty(), "a half-written backup is of no use");
    }

    #[tokio::test]
    async fn recreate_container_without_restore_skips_the_document_copy() {
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_documents(vec![json!({ "id": "a", "tenantId": "t1" })]),
        );

        let result = recreate_container(
            app.handle().clone(),
            RecreateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                container: "items".to_string(),
                restore_data: false,
            },
        )
        .await
        .expect("recreate should succeed");

        assert_eq!(result.imported_count, 0);
        assert_eq!(api.call_count("upsert_document"), 0);
    }

    #[tokio::test]
    async fn duplicate_container_copies_definition_and_documents() {
        let (app, api) = app_with(
            FakeCosmosApi::new()
                .with_container_json(container_json("items", &["/tenantId"]))
                .with_documents(vec![json!({ "id": "a", "tenantId": "t1" })])
                .with_upsert_charge(Some(1.0)),
        );

        let result = duplicate_container(
            app.handle().clone(),
            DuplicateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                source_container: "items".to_string(),
                target_container: "items-copy".to_string(),
                copy_data: true,
            },
        )
        .await
        .expect("duplicate should succeed");

        assert_eq!(result.imported_count, 1);
        assert_eq!(
            api.args_for("create_container"),
            Some(vec!["orders".to_string(), "items-copy".to_string()])
        );
    }

    #[tokio::test]
    async fn duplicate_container_rejects_copying_onto_itself() {
        let (app, api) = app_with(FakeCosmosApi::new());

        let err = duplicate_container(
            app.handle().clone(),
            DuplicateContainerRequest {
                connection_id: "conn-1".to_string(),
                database: "orders".to_string(),
                source_container: "items".to_string(),
                target_container: "items".to_string(),
                copy_data: true,
            },
        )
        .await
        .expect_err("must reject");

        assert!(matches!(err, AppError::InvalidInput(_)));
        assert_eq!(api.call_count("create_container"), 0);
    }

    // --- Azure CLI dependent paths ---------------------------------------
    //
    // These shell out to `az`. Each asserts on the shape of the outcome rather
    // than on success, so they run identically whether or not the machine has
    // an `az login` — exercising the wiring and the error mapping either way.

    #[tokio::test]
    async fn listing_cosmos_accounts_reaches_the_azure_cli() {
        match list_cosmos_accounts_via_azure_cli().await {
            Ok(accounts) => {
                // Whatever comes back must be well-formed.
                for account in accounts {
                    assert!(!account.id.trim().is_empty());
                    assert!(!account.name.trim().is_empty());
                }
            }
            Err(err) => assert!(matches!(err, AppError::Connection(_))),
        }
    }

    #[tokio::test]
    async fn save_connection_via_azure_cli_validates_before_shelling_out() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let err = save_connection_via_azure_cli(
            app.handle().clone(),
            "  ".to_string(),
            "https://acct.documents.azure.com:443/".to_string(),
            "rg".to_string(),
            "acct".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .expect_err("a blank name must be rejected");

        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn save_connection_via_azure_cli_requires_an_endpoint() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let err = save_connection_via_azure_cli(
            app.handle().clone(),
            "Name".to_string(),
            "   ".to_string(),
            "rg".to_string(),
            "acct".to_string(),
            None,
            None,
            None,
            None,
            None,
        )
        .await
        .expect_err("a blank endpoint must be rejected");

        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    #[tokio::test]
    async fn save_connection_via_azure_cli_under_entra_id_never_fetches_a_key() {
        let (app, _) = app_with(FakeCosmosApi::new());

        // Entra ID skips key retrieval entirely, so this path does not depend
        // on `az cosmosdb keys list` succeeding.
        let result = save_connection_via_azure_cli(
            app.handle().clone(),
            "RBAC".to_string(),
            "https://rbac.documents.azure.com:443/".to_string(),
            "rg".to_string(),
            "acct".to_string(),
            Some("sub-1".to_string()),
            None,
            Some(AuthMode::EntraId),
            None,
            None,
        )
        .await
        .expect("entra id path should not need an account key");

        assert_eq!(result.auth_mode, AuthMode::EntraId);
        let stored = crate::store::get_connection(app.handle(), &result.id).unwrap();
        assert!(stored.key.is_empty());
        assert_eq!(
            stored.azure_resource.map(|r| r.account_name),
            Some("acct".to_string())
        );
    }

    #[tokio::test]
    async fn key_auth_via_azure_cli_reaches_the_cli_for_the_account_key() {
        let (app, _) = app_with(FakeCosmosApi::new());

        match save_connection_via_azure_cli(
            app.handle().clone(),
            "Key from CLI".to_string(),
            "https://keyed.documents.azure.com:443/".to_string(),
            "rg".to_string(),
            "acct".to_string(),
            Some("sub-1".to_string()),
            None,
            Some(AuthMode::Key),
            None,
            None,
        )
        .await
        {
            Ok(info) => assert_eq!(info.auth_mode, AuthMode::Key),
            // Not signed in, or the account does not exist: both are Connection.
            Err(err) => assert!(matches!(err, AppError::Connection(_))),
        }
    }

    #[tokio::test]
    async fn a_decryption_profile_is_validated_when_testing_a_connection() {
        let (app, _) = app_with(FakeCosmosApi::new().with_databases(vec!["orders"]));
        let mut profile = test_connection_profile();
        profile.decryption_profile = Some(ConnectionDecryptionProfile {
            auth_method: "azureCli".to_string(),
            key_vault_key_id: "https://vault.vault.azure.net/keys/k/1".to_string(),
        });
        crate::store::save_connection(app.handle(), profile).unwrap();

        // Reaches Key Vault via `az`; signed out yields a Connection error.
        match test_connection(app.handle().clone(), "conn-1".to_string()).await {
            Ok(ok) => assert!(ok),
            Err(err) => assert!(matches!(err, AppError::Connection(_))),
        }
    }

    #[tokio::test]
    async fn a_decryption_profile_must_name_a_supported_auth_method() {
        let (app, _) = app_with(FakeCosmosApi::new());

        let err = save_connection(
            app.handle().clone(),
            "Bad AE".to_string(),
            "https://acct.documents.azure.com:443/".to_string(),
            "a2V5".to_string(),
            None,
            Some(ConnectionDecryptionProfile {
                auth_method: "managedIdentity".to_string(),
                key_vault_key_id: "https://vault.vault.azure.net/keys/k".to_string(),
            }),
            None,
        )
        .await
        .expect_err("only the Azure CLI method is supported");

        assert!(matches!(err, AppError::InvalidInput(_)));
    }

    // --- AI Query ----------------------------------------------------------

    fn app_with_ai(
        api: FakeCosmosApi,
        provider: crate::ai_query::fake::ScriptedAiProvider,
    ) -> (
        tauri::App<MockRuntime>,
        Arc<crate::ai_query::fake::ScriptedAiProvider>,
    ) {
        let (app, _) = app_with(api);
        let provider = Arc::new(provider);
        let shared: SharedAiProvider = provider.clone();
        app.manage(shared);
        (app, provider)
    }

    fn ai_settings_request(api_key: Option<&str>) -> SaveAiSettingsRequest {
        serde_json::from_value(json!({
            "endpoint": "https://res.openai.azure.com",
            "deployment": "gpt-4o",
            "auth_mode": "key",
            "api_key": api_key,
        }))
        .expect("request")
    }

    #[tokio::test]
    async fn ai_settings_are_saved_without_exposing_the_key() {
        let (app, _) = app_with(FakeCosmosApi::new());
        let handle = app.handle().clone();

        assert_eq!(get_ai_settings(handle.clone()).await.unwrap(), None);

        let saved = save_ai_settings(handle.clone(), ai_settings_request(Some("secret")))
            .await
            .unwrap();
        assert!(saved.has_api_key);
        assert!(!serde_json::to_string(&saved).unwrap().contains("secret"));

        // Saving again without a key keeps the stored one.
        let resaved = save_ai_settings(handle.clone(), ai_settings_request(None))
            .await
            .unwrap();
        assert!(resaved.has_api_key);

        delete_ai_settings(handle.clone()).await.unwrap();
        assert_eq!(get_ai_settings(handle).await.unwrap(), None);
    }

    #[tokio::test]
    async fn generating_needs_ai_settings() {
        let (app, provider) = app_with_ai(
            FakeCosmosApi::new(),
            crate::ai_query::fake::ScriptedAiProvider::default(),
        );
        let err = generate_ai_query(
            app.handle().clone(),
            serde_json::from_value(json!({
                "connection_id": "conn-1", "database": "db", "container": "c", "prompt": "x"
            }))
            .unwrap(),
        )
        .await
        .unwrap_err();
        assert!(matches!(err, AppError::InvalidInput(_)));
        assert_eq!(provider.calls(), 0);
    }

    #[tokio::test]
    async fn generates_a_query_through_the_managed_provider() {
        let api = FakeCosmosApi::new()
            .with_container_json(container_json("orders", &["/tenantId"]))
            .with_documents(vec![json!({"id": "1", "tenantId": "a", "status": "open"})]);
        let (app, provider) = app_with_ai(
            api,
            crate::ai_query::fake::ScriptedAiProvider::answering(json!({
                "query": "SELECT c.id FROM c WHERE c.tenantId = 'a'",
                "explanation": "Ids for tenant a.",
                "partition_key_value": "a"
            })),
        );
        save_ai_settings(app.handle().clone(), ai_settings_request(Some("k")))
            .await
            .unwrap();

        let result = generate_ai_query(
            app.handle().clone(),
            serde_json::from_value(json!({
                "connection_id": "conn-1",
                "database": "shop",
                "container": "orders",
                "prompt": "ids for tenant a",
                "current_query": "SELECT * FROM c"
            }))
            .unwrap(),
        )
        .await
        .unwrap();

        assert_eq!(result.query, "SELECT c.id FROM c WHERE c.tenantId = 'a'");
        assert_eq!(result.partition_key_value.as_deref(), Some("a"));
        assert_eq!(result.sampled_documents, 1);
        assert_eq!(provider.calls(), 1);
    }
}
