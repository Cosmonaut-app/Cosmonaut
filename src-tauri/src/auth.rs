//! Microsoft Entra ID token acquisition for the Cosmos DB data plane.
//!
//! Tokens come from the Azure CLI's cached login, matching how the rest of the
//! app reaches Azure (see [`crate::azure_cli`] and the Key Vault unwrap in
//! [`crate::always_encrypted`]). A native `azure_identity` credential chain
//! would remove the `az` dependency and is the natural follow-up; it is not
//! required for RBAC connections to work.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use azure_core::credentials::{AccessToken, Secret, TokenCredential, TokenRequestOptions};
use azure_core::time::OffsetDateTime;
use once_cell::sync::Lazy;
use serde::Deserialize;

use crate::azure_cli;
use crate::error::AppError;

/// The Cosmos DB data-plane audience. `az` wants this resource form; callers
/// and the SDK use the `/.default` scope form, which [`is_cosmos_scope`] accepts.
const COSMOS_RESOURCE: &str = "https://cosmos.azure.com";

/// Refresh this long before expiry so a token can't lapse mid-request.
const EXPIRY_SKEW_SECONDS: i64 = 300;

/// Whether a requested scope refers to the Cosmos DB data plane.
fn is_cosmos_scope(scope: &str) -> bool {
    let normalized = scope.trim_end_matches("/.default").trim_end_matches('/');
    normalized.eq_ignore_ascii_case(COSMOS_RESOURCE)
}

/// Fetches the raw `az account get-access-token` JSON.
///
/// Injectable so the token lifecycle can be tested without an `az login`;
/// production always uses [`fetch_token_via_az`].
type TokenFetcher =
    Arc<dyn Fn() -> Pin<Box<dyn Future<Output = Result<String, AppError>> + Send>> + Send + Sync>;

/// A [`TokenCredential`] backed by `az account get-access-token`.
///
/// Every REST call needs a token, so the result is cached until shortly before
/// expiry — without this, each request would spawn an `az` process.
#[derive(Clone)]
pub struct AzureCliCredential {
    cached: Arc<RwLock<Option<AccessToken>>>,
    fetch: TokenFetcher,
}

// The fetcher is an opaque closure, so the derived Debug cannot be used — and
// the cached token must never be printed.
impl std::fmt::Debug for AzureCliCredential {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AzureCliCredential").finish_non_exhaustive()
    }
}

/// Invokes the Azure CLI for a Cosmos DB token.
async fn fetch_token_via_az() -> Result<String, AppError> {
    azure_cli::run_non_empty(
        &[
            "account",
            "get-access-token",
            "--resource",
            COSMOS_RESOURCE,
            "--output",
            "json",
        ],
        "get a Cosmos DB access token",
        "Azure CLI returned an empty Cosmos DB access token.",
    )
    .await
}

/// The subset of `az account get-access-token --output json` we need.
#[derive(Deserialize)]
struct AzCliToken {
    #[serde(rename = "accessToken")]
    access_token: String,
    /// Seconds since the Unix epoch. Present on modern `az`; when absent we
    /// fall back to treating the token as immediately stale, which costs an
    /// extra `az` invocation but never serves an expired token.
    #[serde(rename = "expires_on")]
    expires_on: Option<i64>,
}

/// Parses the `az account get-access-token --output json` payload.
///
/// A missing `expires_on` yields a token that is already outside the cache
/// window, so it is used once and then refetched rather than trusted forever.
fn parse_az_token_response(raw: &str) -> Result<AccessToken, AppError> {
    let parsed: AzCliToken = serde_json::from_str(raw).map_err(|e| {
        AppError::Connection(format!(
            "Could not parse the Azure CLI access token response: {}",
            e
        ))
    })?;

    if parsed.access_token.trim().is_empty() {
        return Err(AppError::Connection(
            "Azure CLI returned an empty Cosmos DB access token.".to_string(),
        ));
    }

    let expires_on = parsed
        .expires_on
        .and_then(|seconds| OffsetDateTime::from_unix_timestamp(seconds).ok())
        .unwrap_or_else(OffsetDateTime::now_utc);

    Ok(AccessToken::new(parsed.access_token, expires_on))
}

impl AzureCliCredential {
    pub fn new() -> Self {
        Self::with_fetcher(Arc::new(|| Box::pin(fetch_token_via_az())))
    }

    /// Builds a credential over an arbitrary token source.
    pub fn with_fetcher(fetch: TokenFetcher) -> Self {
        Self {
            cached: Arc::new(RwLock::new(None)),
            fetch,
        }
    }

    /// Returns a valid access token, reusing the cached one when it
    /// has more than [`EXPIRY_SKEW_SECONDS`] of life left.
    pub async fn access_token(&self) -> Result<Secret, AppError> {
        if let Some(token) = self.cached_token(OffsetDateTime::now_utc()) {
            return Ok(token);
        }

        let raw = (self.fetch)().await?;
        let token = parse_az_token_response(&raw)?;
        let secret = token.token.clone();

        if let Ok(mut cached) = self.cached.write() {
            *cached = Some(token);
        }

        Ok(secret)
    }

    /// The cached token, if it is still comfortably valid at `now`.
    fn cached_token(&self, now: OffsetDateTime) -> Option<Secret> {
        let cached = self.cached.read().ok()?;
        let token = cached.as_ref()?;
        let remaining = token.expires_on - now;
        (remaining.whole_seconds() > EXPIRY_SKEW_SECONDS).then(|| token.token.clone())
    }

    /// The expiry of the cached token, if any.
    fn cached_expiry(&self) -> Option<OffsetDateTime> {
        self.cached
            .read()
            .ok()
            .and_then(|cached| cached.as_ref().map(|token| token.expires_on))
    }
}

impl Default for AzureCliCredential {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait::async_trait]
impl TokenCredential for AzureCliCredential {
    async fn get_token(
        &self,
        scopes: &[&str],
        _options: Option<TokenRequestOptions<'_>>,
    ) -> azure_core::Result<AccessToken> {
        // This credential only ever serves Cosmos DB. Refuse anything else
        // rather than hand back a token for the wrong audience, which would
        // fail confusingly at the far end.
        if !scopes.iter().all(|scope| is_cosmos_scope(scope)) {
            return Err(azure_core::Error::with_message(
                azure_core::error::ErrorKind::Credential,
                format!(
                    "AzureCliCredential only issues Cosmos DB tokens, but {:?} was requested.",
                    scopes
                ),
            ));
        }

        let secret = self.access_token().await.map_err(|e| {
            azure_core::Error::with_message(azure_core::error::ErrorKind::Credential, e.to_string())
        })?;
        let expires_on = self.cached_expiry().unwrap_or_else(OffsetDateTime::now_utc);
        Ok(AccessToken::new(secret, expires_on))
    }
}

/// The process-wide Cosmos DB credential.
///
/// Shared so the token cache is shared: every Entra ID connection and the SDK
/// client cache draw by the same token rather than each spawning `az`.
static COSMOS_CREDENTIAL: Lazy<Arc<AzureCliCredential>> =
    Lazy::new(|| Arc::new(AzureCliCredential::new()));

pub fn cosmos_credential() -> Arc<AzureCliCredential> {
    COSMOS_CREDENTIAL.clone()
}

/// The audience Azure OpenAI accepts Entra ID tokens for.
const AZURE_OPENAI_RESOURCE: &str = "https://cognitiveservices.azure.com";

async fn fetch_azure_openai_token_via_az() -> Result<String, AppError> {
    azure_cli::run_non_empty(
        &[
            "account",
            "get-access-token",
            "--resource",
            AZURE_OPENAI_RESOURCE,
            "--output",
            "json",
        ],
        "get an Azure OpenAI access token",
        "Azure CLI returned an empty Azure OpenAI access token.",
    )
    .await
}

/// The process-wide Azure OpenAI credential, used by AI Query under Entra ID.
///
/// Its own cache, because a token is only good for the audience it was issued
/// for. It is read through [`AzureCliCredential::access_token`] only; the
/// [`TokenCredential`] impl stays Cosmos-only.
static AZURE_OPENAI_CREDENTIAL: Lazy<Arc<AzureCliCredential>> = Lazy::new(|| {
    Arc::new(AzureCliCredential::with_fetcher(Arc::new(|| {
        Box::pin(fetch_azure_openai_token_via_az())
    })))
});

pub fn azure_openai_credential() -> Arc<AzureCliCredential> {
    AZURE_OPENAI_CREDENTIAL.clone()
}

#[cfg(test)]
mod tests {
    use super::*;
    use azure_core::time::Duration;
    use std::sync::atomic::{AtomicUsize, Ordering};

    const COSMOS_SCOPE_FOR_TESTS: &str = "https://cosmos.azure.com/.default";

    #[test]
    fn cached_token_is_reused_within_the_validity_window() {
        let credential = AzureCliCredential::new();
        let now = OffsetDateTime::now_utc();
        *credential.cached.write().unwrap() =
            Some(AccessToken::new("token-a", now + Duration::seconds(3600)));

        assert_eq!(
            credential.cached_token(now).map(|s| s.secret().to_string()),
            Some("token-a".to_string())
        );
    }

    #[test]
    fn cached_token_is_discarded_once_expired() {
        let credential = AzureCliCredential::new();
        let now = OffsetDateTime::now_utc();
        *credential.cached.write().unwrap() =
            Some(AccessToken::new("token-a", now - Duration::seconds(1)));

        assert!(credential.cached_token(now).is_none());
    }

    #[test]
    fn cached_token_is_discarded_inside_the_expiry_skew() {
        let credential = AzureCliCredential::new();
        let now = OffsetDateTime::now_utc();
        // Still technically valid, but too close to expiry to start a request with.
        *credential.cached.write().unwrap() = Some(AccessToken::new(
            "token-a",
            now + Duration::seconds(EXPIRY_SKEW_SECONDS - 1),
        ));

        assert!(credential.cached_token(now).is_none());
    }

    #[test]
    fn empty_cache_yields_no_token() {
        let credential = AzureCliCredential::new();
        assert!(credential.cached_token(OffsetDateTime::now_utc()).is_none());
    }

    #[test]
    fn cosmos_scopes_are_recognized_in_every_spelling() {
        assert!(is_cosmos_scope(COSMOS_SCOPE_FOR_TESTS));
        assert!(is_cosmos_scope("https://cosmos.azure.com"));
        assert!(is_cosmos_scope("https://cosmos.azure.com/"));
        assert!(is_cosmos_scope("https://Cosmos.Azure.Com/.default"));
    }

    #[test]
    fn foreign_scopes_are_rejected() {
        assert!(!is_cosmos_scope("https://vault.azure.net/.default"));
        assert!(!is_cosmos_scope("https://management.azure.com/.default"));
        assert!(!is_cosmos_scope(""));
    }

    #[tokio::test]
    async fn get_token_refuses_a_non_cosmos_audience() {
        let credential = AzureCliCredential::new();
        // A cached token must not be handed out for the wrong audience.
        *credential.cached.write().unwrap() = Some(AccessToken::new(
            "token-a",
            OffsetDateTime::now_utc() + Duration::seconds(3600),
        ));

        let err = credential
            .get_token(&["https://vault.azure.net/.default"], None)
            .await
            .expect_err("a Key Vault scope must not yield a Cosmos token");
        assert!(err.to_string().contains("only issues Cosmos DB tokens"));
    }

    /// A credential whose "CLI" returns canned JSON, counting invocations so
    /// tests can assert the cache actually prevents repeat calls.
    fn credential_returning(
        responses: Vec<Result<String, AppError>>,
    ) -> (AzureCliCredential, Arc<AtomicUsize>) {
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        let responses = Arc::new(std::sync::Mutex::new(responses.into_iter()));

        let credential = AzureCliCredential::with_fetcher(Arc::new(move || {
            let counter = counter.clone();
            let responses = responses.clone();
            Box::pin(async move {
                counter.fetch_add(1, Ordering::SeqCst);
                responses
                    .lock()
                    .unwrap()
                    .next()
                    .expect("the fetcher was called more times than the test expected")
            })
        }));

        (credential, calls)
    }

    /// Mimics a real `az account get-access-token --output json` payload.
    fn az_response(token: &str, expires_in_seconds: i64) -> String {
        let expires_on =
            (OffsetDateTime::now_utc() + Duration::seconds(expires_in_seconds)).unix_timestamp();
        format!(
            r#"{{"accessToken":"{}","expiresOn":"2026-01-01 00:00:00.000000","expires_on":{},"subscription":"sub","tenant":"tenant","tokenType":"Bearer"}}"#,
            token, expires_on
        )
    }

    #[tokio::test]
    async fn a_token_is_fetched_once_and_then_served_from_cache() {
        let (credential, calls) = credential_returning(vec![Ok(az_response("token-a", 3600))]);

        let first = credential.access_token().await.unwrap();
        let second = credential.access_token().await.unwrap();

        assert_eq!(first.secret(), "token-a");
        assert_eq!(second.secret(), "token-a");
        // The whole point of the cache: one `az` invocation, not two.
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn a_token_inside_the_expiry_skew_is_refetched() {
        let (credential, calls) = credential_returning(vec![
            Ok(az_response("stale", EXPIRY_SKEW_SECONDS - 10)),
            Ok(az_response("fresh", 3600)),
        ]);

        let first = credential.access_token().await.unwrap();
        let second = credential.access_token().await.unwrap();

        assert_eq!(first.secret(), "stale");
        // Too close to expiry to reuse, so the second call goes back to `az`.
        assert_eq!(second.secret(), "fresh");
        assert_eq!(calls.load(Ordering::SeqCst), 2);
    }

    #[tokio::test]
    async fn a_fetch_failure_is_surfaced_and_nothing_is_cached() {
        let (credential, _) = credential_returning(vec![Err(AppError::Connection(
            "az login required".to_string(),
        ))]);

        let err = credential.access_token().await.expect_err("must propagate");
        assert!(err.to_string().contains("az login required"));
        assert!(credential.cached_expiry().is_none());
    }

    #[tokio::test]
    async fn get_token_reports_the_expiry_of_a_freshly_fetched_token() {
        let (credential, _) = credential_returning(vec![Ok(az_response("token-a", 3600))]);

        let token = credential
            .get_token(&[COSMOS_SCOPE_FOR_TESTS], None)
            .await
            .unwrap();

        assert_eq!(token.token.secret(), "token-a");
        // A far-future expiry proves the parsed value was used rather than the
        // `now()` fallback, which would make the SDK refresh on every call.
        assert!(token.expires_on > OffsetDateTime::now_utc() + Duration::seconds(3000));
    }

    #[tokio::test]
    async fn get_token_propagates_a_fetch_failure_as_a_credential_error() {
        let (credential, _) =
            credential_returning(vec![Err(AppError::Connection("no az".to_string()))]);

        let err = credential
            .get_token(&[COSMOS_SCOPE_FOR_TESTS], None)
            .await
            .expect_err("must fail");
        assert!(err.to_string().contains("no az"));
    }

    #[test]
    fn a_real_az_payload_parses_into_token_and_expiry() {
        // Field set taken from a live `az account get-access-token` response.
        let raw = az_response("header.payload.signature", 3600);

        let token = parse_az_token_response(&raw).unwrap();

        assert_eq!(token.token.secret(), "header.payload.signature");
        assert!(token.expires_on > OffsetDateTime::now_utc());
    }

    #[test]
    fn a_payload_without_an_expiry_is_treated_as_immediately_stale() {
        // Rather than trusting it forever, the token falls outside the cache
        // window so the next call refetches.
        let raw = r#"{"accessToken":"token-a"}"#;

        let token = parse_az_token_response(raw).unwrap();

        assert_eq!(token.token.secret(), "token-a");
        assert!(token.expires_on <= OffsetDateTime::now_utc());
    }

    #[test]
    fn an_out_of_range_expiry_falls_back_to_stale() {
        let raw = format!(r#"{{"accessToken":"token-a","expires_on":{}}}"#, i64::MAX);

        let token = parse_az_token_response(&raw).unwrap();

        assert!(token.expires_on <= OffsetDateTime::now_utc());
    }

    #[test]
    fn malformed_json_is_reported_as_a_connection_error() {
        let err = parse_az_token_response("not json").expect_err("must fail");

        assert!(matches!(err, AppError::Connection(_)));
        assert!(err.to_string().contains("Could not parse"));
    }

    #[test]
    fn an_empty_access_token_is_rejected() {
        let err = parse_az_token_response(r#"{"accessToken":"   "}"#).expect_err("must fail");

        assert!(err.to_string().contains("empty Cosmos DB access token"));
    }

    #[test]
    fn the_process_wide_credential_is_shared() {
        // A shared cache is the reason this is a singleton; two handles must
        // point at the same allocation.
        assert!(Arc::ptr_eq(&cosmos_credential(), &cosmos_credential()));
    }

    #[test]
    fn debug_output_never_reveals_the_cached_token() {
        let (credential, _) = credential_returning(vec![]);
        *credential.cached.write().unwrap() = Some(AccessToken::new(
            "super-secret",
            OffsetDateTime::now_utc() + Duration::seconds(3600),
        ));

        assert!(!format!("{:?}", credential).contains("super-secret"));
    }

    #[test]
    fn the_default_credential_uses_the_azure_cli() {
        // Exercises the Default impl and the production fetcher wiring.
        let credential = AzureCliCredential::default();
        assert!(credential.cached_expiry().is_none());
    }

    /// Drives the real `az` invocation.
    ///
    /// Deliberately asserts on the *shape* of the outcome rather than success,
    /// so it passes whether or not the machine has an `az login` — signed in
    /// yields a JWT, signed out (or no `az` at all) yields a connection error.
    /// Either way the wiring and error mapping are executed.
    #[tokio::test]
    async fn the_production_fetcher_invokes_the_azure_cli() {
        match fetch_token_via_az().await {
            Ok(raw) => {
                let token = parse_az_token_response(&raw)
                    .expect("a successful az call must return parseable JSON");
                assert!(
                    token.token.secret().len() > 100,
                    "expected a JWT-sized token"
                );
            }
            Err(err) => {
                // Not signed in, or `az` is absent: both surface as Connection.
                assert!(matches!(err, AppError::Connection(_)));
            }
        }
    }

    #[tokio::test]
    async fn a_credential_over_the_production_fetcher_reaches_the_azure_cli() {
        // Same environment-independent contract, one level up: `access_token`
        // either caches a real token or reports a connection error.
        let credential = AzureCliCredential::new();

        match credential.access_token().await {
            Ok(secret) => {
                assert!(!secret.secret().is_empty());
                assert!(credential.cached_expiry().is_some());
            }
            Err(err) => {
                assert!(matches!(err, AppError::Connection(_)));
                assert!(credential.cached_expiry().is_none());
            }
        }
    }

    #[tokio::test]
    async fn get_token_serves_the_cached_access_token() {
        let credential = AzureCliCredential::new();
        let expires_on = OffsetDateTime::now_utc() + Duration::seconds(3600);
        *credential.cached.write().unwrap() = Some(AccessToken::new("token-a", expires_on));

        let token = credential
            .get_token(&[COSMOS_SCOPE_FOR_TESTS], None)
            .await
            .expect("cached token should satisfy the request without invoking az");
        assert_eq!(token.token.secret(), "token-a");
        assert_eq!(token.expires_on, expires_on);
    }
}
