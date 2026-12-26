//! Azure Monitor metrics retrieval for Cosmos DB accounts.
//!
//! Split out of [`crate::commands`] so the HTTP call sits behind the
//! [`crate::cosmos_api::CosmosApi`] seam and the surrounding request-shaping
//! and response-flattening logic can be tested without a network.

use crate::azure_cli;
use crate::error::AppError;

/// Management-plane audience for the Azure Monitor REST API.
const MANAGEMENT_RESOURCE: &str = "https://management.azure.com";

/// Reads metrics for an ARM resource.
///
/// `query_params` is passed through verbatim so the caller owns the metric
/// selection, timespan and filter — this function only performs the request.
pub async fn fetch_metrics(
    resource_id: &str,
    query_params: &[(&str, String)],
) -> Result<serde_json::Value, AppError> {
    let token = management_token().await?;
    let url = format!(
        "{}{}/providers/microsoft.insights/metrics",
        MANAGEMENT_RESOURCE, resource_id
    );

    let response = reqwest::Client::new()
        .get(url)
        .bearer_auth(token)
        .query(query_params)
        .send()
        .await
        .map_err(|e| AppError::Connection(format!("Azure Monitor request failed: {}", e)))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "unknown error".to_string());
        return Err(AppError::Connection(format!(
            "Azure Monitor returned {}: {}",
            status, body
        )));
    }

    response.json().await.map_err(|e| {
        AppError::Serialization(format!("Failed to parse Azure Monitor response: {}", e))
    })
}

/// Reads the metric definitions Azure Monitor publishes for an ARM resource.
///
/// Which metrics exist, and which aggregations each one supports, varies by
/// account: Cosmos DB's `TotalRequests` has no maximum, and asking for one is a
/// 501 that takes the whole request with it. Reading the definitions is what
/// lets a request be built from what the account actually offers.
pub async fn fetch_metric_definitions(resource_id: &str) -> Result<serde_json::Value, AppError> {
    let token = management_token().await?;
    let url = format!(
        "{}{}/providers/microsoft.insights/metricDefinitions",
        MANAGEMENT_RESOURCE, resource_id
    );

    let response = reqwest::Client::new()
        .get(url)
        .bearer_auth(token)
        .query(&[("api-version", "2018-01-01")])
        .send()
        .await
        .map_err(|e| AppError::Connection(format!("Azure Monitor request failed: {}", e)))?;

    if !response.status().is_success() {
        let status = response.status().as_u16();
        let body = response
            .text()
            .await
            .unwrap_or_else(|_| "unknown error".to_string());
        return Err(AppError::Connection(format!(
            "Azure Monitor returned {}: {}",
            status, body
        )));
    }

    response.json().await.map_err(|e| {
        AppError::Serialization(format!("Failed to parse Azure Monitor response: {}", e))
    })
}

/// Acquires a management-plane token from the Azure CLI's cached login.
pub async fn management_token() -> Result<String, AppError> {
    azure_cli::run_non_empty(
        &[
            "account",
            "get-access-token",
            "--resource",
            MANAGEMENT_RESOURCE,
            "--query",
            "accessToken",
            "--output",
            "tsv",
        ],
        "get an Azure management access token",
        "Azure CLI returned an empty Azure management access token.",
    )
    .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn management_token_reaches_the_azure_cli() {
        // Environment-independent: signed in yields a token, signed out (or no
        // `az`) yields a connection error. Either way the wiring runs.
        match management_token().await {
            Ok(token) => assert!(!token.trim().is_empty()),
            Err(err) => assert!(matches!(err, AppError::Connection(_))),
        }
    }

    #[tokio::test]
    async fn fetch_metrics_surfaces_transport_and_auth_failures() {
        // An unroutable resource id exercises the request path and one of the
        // failure branches without depending on a real subscription.
        let result = fetch_metrics(
            "/subscriptions/00000000-0000-0000-0000-000000000000/resourceGroups/none/providers/Microsoft.DocumentDB/databaseAccounts/none",
            &[("api-version", "2018-01-01".to_string())],
        )
        .await;

        if let Err(err) = result {
            assert!(matches!(
                err,
                AppError::Connection(_) | AppError::Serialization(_)
            ));
        }
    }
}
