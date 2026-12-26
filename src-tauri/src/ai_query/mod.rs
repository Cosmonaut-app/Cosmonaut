//! AI Query: turns a plain-language request into a Cosmos DB query.
//!
//! The flow is read, ask, check:
//! 1. Read the container's partition key and indexing policy, and sample a few
//!    documents for their shape (never their values).
//! 2. Ask the configured model for a query, with rules for keeping RU low.
//! 3. Check the answer: it must be a SELECT this app can actually run, and it
//!    is reviewed against the indexing policy so the user sees where RU goes.
//!    An answer the app cannot run is sent back once for a rewrite.
//!
//! Providers sit behind [`AiProvider`] so a new one is a new match arm in
//! [`LiveAiProvider`], and tests run the whole flow against a scripted fake.

pub mod azure_openai;
pub mod container;
pub mod prompt;
pub mod review;
pub mod schema;
pub mod settings;

use std::sync::Arc;

use futures::StreamExt;
use serde::{Deserialize, Serialize};

use crate::cosmos_api::SharedCosmosApi;
use crate::error::AppError;
use crate::models::ConnectionProfile;
use crate::query_shape::{self, QueryShape};

use container::ContainerFacts;
use prompt::{ChatMessage, GeneratedQuery, PromptContext, MAX_PROMPT_CHARS};
use review::{NoteSeverity, ReviewNote};
use settings::{AiProviderKind, AiSettings};

/// How many documents are read to learn the container's shape. Enough to see
/// optional fields; few enough to cost a handful of RU.
const SAMPLE_SIZE: usize = 20;

/// Model calls per request: the first answer plus one rewrite.
const MAX_ATTEMPTS: usize = 2;

/// A chat model that answers with text.
#[async_trait::async_trait]
pub trait AiProvider: Send + Sync {
    async fn complete(
        &self,
        settings: &AiSettings,
        messages: &[ChatMessage],
    ) -> Result<String, AppError>;
}

pub type SharedAiProvider = Arc<dyn AiProvider>;

/// Dispatches to the service the settings name.
pub struct LiveAiProvider;

#[async_trait::async_trait]
impl AiProvider for LiveAiProvider {
    async fn complete(
        &self,
        settings: &AiSettings,
        messages: &[ChatMessage],
    ) -> Result<String, AppError> {
        match settings.provider {
            AiProviderKind::AzureOpenai => azure_openai::complete(settings, messages).await,
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct AiQueryRequest {
    pub connection_id: String,
    pub database: String,
    pub container: String,
    /// What the user wants, in their words.
    pub prompt: String,
    /// The editor's query, so "add a filter to this" has something to refer to.
    #[serde(default)]
    pub current_query: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiQueryResult {
    pub query: String,
    pub explanation: String,
    /// Set when the query is limited to one partition key value, so the editor
    /// can run it scoped to that partition.
    pub partition_key_value: Option<String>,
    pub notes: Vec<ReviewNote>,
    pub sampled_documents: usize,
}

/// Generates a query for `request` on the container it names.
pub async fn generate(
    api: &SharedCosmosApi,
    provider: &dyn AiProvider,
    profile: &ConnectionProfile,
    settings: &AiSettings,
    request: &AiQueryRequest,
    now: chrono::DateTime<chrono::Utc>,
) -> Result<AiQueryResult, AppError> {
    let ask = request.prompt.trim();
    if ask.is_empty() {
        return Err(AppError::InvalidInput(
            "Describe the data you want to query.".to_string(),
        ));
    }
    if ask.chars().count() > MAX_PROMPT_CHARS {
        return Err(AppError::InvalidInput(format!(
            "Keep the request under {MAX_PROMPT_CHARS} characters."
        )));
    }

    let mut degraded = Vec::new();
    let facts = match api
        .get_container(profile, &request.database, &request.container)
        .await
    {
        Ok(json) => Some(ContainerFacts::from_container_json(&json)),
        Err(err) => {
            degraded.push(ReviewNote {
                severity: NoteSeverity::Info,
                code: "container_unread",
                message: format!(
                    "The container definition could not be read ({err}), so the query was \
                     written without its partition key and indexing policy."
                ),
            });
            None
        }
    };

    let documents = match sample_documents(api, profile, request).await {
        Ok(documents) => documents,
        Err(err) => {
            degraded.push(ReviewNote {
                severity: NoteSeverity::Info,
                code: "sample_failed",
                message: format!(
                    "No documents could be sampled ({err}), so field names were guessed from \
                     the request."
                ),
            });
            Vec::new()
        }
    };
    let schema = schema::infer_schema(&documents);

    let mut messages = prompt::build_messages(
        &PromptContext {
            database: &request.database,
            container: &request.container,
            facts: facts.as_ref(),
            schema: &schema,
            current_query: request.current_query.as_deref(),
            now,
        },
        ask,
    );

    let mut attempt = 0;
    let (generated, problem) = loop {
        attempt += 1;
        let answer = provider.complete(settings, &messages).await?;
        let mut generated = prompt::parse_response(&answer)?;
        generated.partition_key_value = verified_partition_key_value(&generated, facts.as_ref());

        match problem_with(&generated) {
            Some(problem) if attempt < MAX_ATTEMPTS => {
                messages.push(ChatMessage::assistant(answer));
                messages.push(prompt::correction_message(&problem));
            }
            problem => break (generated, problem),
        }
    };

    let mut notes = degraded;
    if let Some(problem) = problem {
        notes.push(ReviewNote {
            severity: NoteSeverity::Warning,
            code: "unsupported_query",
            message: format!("This query will not run as written: {problem}."),
        });
    }
    if let Some(facts) = facts.as_ref() {
        notes.extend(review::review(
            &generated.query,
            facts,
            generated.partition_key_value.as_deref(),
        ));
    }

    Ok(AiQueryResult {
        query: generated.query,
        explanation: generated.explanation,
        partition_key_value: generated.partition_key_value,
        notes,
        sampled_documents: schema.sampled_documents,
    })
}

async fn sample_documents(
    api: &SharedCosmosApi,
    profile: &ConnectionProfile,
    request: &AiQueryRequest,
) -> Result<Vec<serde_json::Value>, AppError> {
    let query = format!("SELECT TOP {SAMPLE_SIZE} * FROM c");
    let mut pages = api
        .query_documents(profile, &request.database, &request.container, &query, None)
        .await?;
    let mut documents = Vec::new();
    while let Some(page) = pages.next().await {
        documents.extend(page?.items);
        if documents.len() >= SAMPLE_SIZE {
            documents.truncate(SAMPLE_SIZE);
            break;
        }
    }
    Ok(documents)
}

/// Keeps the model's partition key value only when it is safe to scope the
/// run to it: one partition key path, and the value appears in the query as a
/// literal. A value the query does not filter on would silently return nothing.
fn verified_partition_key_value(
    generated: &GeneratedQuery,
    facts: Option<&ContainerFacts>,
) -> Option<String> {
    let value = generated.partition_key_value.as_deref()?;
    let facts = facts?;
    if facts.partition_key_paths.len() != 1 {
        return None;
    }
    let literal = format!("'{}'", value.replace('\'', "\\'"));
    generated
        .query
        .contains(&literal)
        .then(|| value.to_string())
}

/// Why this app cannot use a generated query, if it cannot.
fn problem_with(generated: &GeneratedQuery) -> Option<String> {
    let masked = review::mask_string_literals(&generated.query);
    if !masked.trim_start().to_uppercase().starts_with("SELECT ") {
        return Some("it must be a single SELECT statement".to_string());
    }
    if masked.contains(';') {
        return Some("it must be a single statement".to_string());
    }
    // A query scoped to one partition is executed whole by Cosmos DB, so any
    // shape is fine there.
    if generated.partition_key_value.is_some() {
        return None;
    }
    match query_shape::classify(&generated.query) {
        QueryShape::Unsupported(what) => {
            Some(format!("this app cannot run {what} across partitions"))
        }
        _ => None,
    }
}

#[cfg(test)]
pub mod fake {
    use super::*;
    use std::sync::Mutex;

    /// Answers with scripted replies in order and records what it was asked.
    #[derive(Default)]
    pub struct ScriptedAiProvider {
        replies: Mutex<Vec<Result<String, AppError>>>,
        pub conversations: Mutex<Vec<Vec<ChatMessage>>>,
    }

    impl ScriptedAiProvider {
        pub fn new(replies: Vec<Result<String, AppError>>) -> Self {
            Self {
                replies: Mutex::new(replies.into_iter().rev().collect()),
                conversations: Mutex::default(),
            }
        }

        pub fn answering(json: serde_json::Value) -> Self {
            Self::new(vec![Ok(json.to_string())])
        }

        pub fn calls(&self) -> usize {
            self.conversations.lock().unwrap().len()
        }
    }

    #[async_trait::async_trait]
    impl AiProvider for ScriptedAiProvider {
        async fn complete(
            &self,
            _settings: &AiSettings,
            messages: &[ChatMessage],
        ) -> Result<String, AppError> {
            self.conversations.lock().unwrap().push(messages.to_vec());
            self.replies
                .lock()
                .unwrap()
                .pop()
                .unwrap_or_else(|| Err(AppError::Connection("no scripted reply".to_string())))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::fake::ScriptedAiProvider;
    use super::*;
    use crate::cosmos_api::QueryPage;
    use crate::fake_cosmos_api::FakeCosmosApi;
    use crate::models::AuthMode;
    use chrono::TimeZone;
    use serde_json::json;

    fn profile() -> ConnectionProfile {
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

    fn request(prompt: &str) -> AiQueryRequest {
        AiQueryRequest {
            connection_id: "conn-1".to_string(),
            database: "shop".to_string(),
            container: "orders".to_string(),
            prompt: prompt.to_string(),
            current_query: None,
        }
    }

    fn api() -> FakeCosmosApi {
        FakeCosmosApi::new()
            .with_container_json(json!({
                "id": "orders",
                "partitionKey": {"paths": ["/tenantId"]},
                "indexingPolicy": {
                    "includedPaths": [{"path": "/*"}],
                    "excludedPaths": [{"path": "/payload/*"}]
                }
            }))
            .with_query_pages(vec![QueryPage::with_items(vec![
                json!({"id": "1", "tenantId": "acme", "status": "open", "email": "a@b.c"}),
                json!({"id": "2", "tenantId": "beta", "status": "closed"}),
            ])])
    }

    async fn run(
        api: FakeCosmosApi,
        provider: &ScriptedAiProvider,
        ask: &str,
    ) -> Result<AiQueryResult, AppError> {
        let shared: SharedCosmosApi = Arc::new(api);
        generate(
            &shared,
            provider,
            &profile(),
            &AiSettings::for_tests(AuthMode::Key, "k"),
            &request(ask),
            chrono::Utc.with_ymd_and_hms(2026, 10, 2, 12, 0, 0).unwrap(),
        )
        .await
    }

    #[tokio::test]
    async fn generates_a_reviewed_single_partition_query() {
        let provider = ScriptedAiProvider::answering(json!({
            "query": "SELECT c.id, c.status FROM c WHERE c.tenantId = 'acme' AND c.status = 'open'",
            "explanation": "Open orders for acme.",
            "partition_key_value": "acme"
        }));

        let result = run(api(), &provider, "open orders for acme").await.unwrap();

        assert_eq!(result.partition_key_value.as_deref(), Some("acme"));
        assert_eq!(result.sampled_documents, 2);
        assert_eq!(result.explanation, "Open orders for acme.");
        assert_eq!(result.notes.len(), 1);
        assert_eq!(result.notes[0].code, "single_partition");
        assert_eq!(provider.calls(), 1);
    }

    #[tokio::test]
    async fn sends_shape_but_not_values_to_the_model() {
        let provider = ScriptedAiProvider::answering(json!({"query": "SELECT * FROM c"}));
        run(api(), &provider, "everything").await.unwrap();

        let conversations = provider.conversations.lock().unwrap();
        let user = &conversations[0][1].content;
        assert!(user.contains("c.email: string (1/2)"));
        assert!(user.contains("Partition key: /tenantId"));
        assert!(!user.contains("a@b.c"));
        assert!(!user.contains("acme"));
    }

    #[tokio::test]
    async fn samples_with_a_bounded_cross_partition_query() {
        let api = api();
        let provider = ScriptedAiProvider::answering(json!({"query": "SELECT * FROM c"}));
        run(api.clone(), &provider, "everything").await.unwrap();

        let args = api.args_for("query_documents").expect("sampled");
        assert!(
            args.iter().any(|a| a == "SELECT TOP 20 * FROM c"),
            "{args:?}"
        );
    }

    #[tokio::test]
    async fn asks_for_a_rewrite_when_the_shape_cannot_run() {
        let provider = ScriptedAiProvider::new(vec![
            Ok(
                json!({"query": "SELECT * FROM c ORDER BY c._ts DESC OFFSET 0 LIMIT 10"})
                    .to_string(),
            ),
            Ok(json!({"query": "SELECT TOP 10 * FROM c ORDER BY c._ts DESC"}).to_string()),
        ]);

        let result = run(api(), &provider, "latest 10").await.unwrap();

        assert_eq!(result.query, "SELECT TOP 10 * FROM c ORDER BY c._ts DESC");
        assert_eq!(provider.calls(), 2);
        let conversations = provider.conversations.lock().unwrap();
        let retry = &conversations[1];
        assert_eq!(retry.len(), 4);
        assert_eq!(retry[2].role, "assistant");
        assert!(retry[3].content.contains("OFFSET/LIMIT"));
        assert!(!result.notes.iter().any(|n| n.code == "unsupported_query"));
    }

    #[tokio::test]
    async fn returns_the_last_attempt_with_a_warning_when_rewrites_run_out() {
        let bad = json!({"query": "SELECT AVG(c.total) FROM c"}).to_string();
        let provider = ScriptedAiProvider::new(vec![Ok(bad.clone()), Ok(bad)]);

        let result = run(api(), &provider, "average total").await.unwrap();

        assert_eq!(provider.calls(), MAX_ATTEMPTS);
        let warning = result
            .notes
            .iter()
            .find(|n| n.code == "unsupported_query")
            .expect("warning");
        assert_eq!(warning.severity, NoteSeverity::Warning);
        assert!(warning.message.contains("AVG"));
    }

    #[tokio::test]
    async fn rejects_statements_other_than_select() {
        let provider = ScriptedAiProvider::new(vec![
            Ok(json!({"query": "DELETE FROM c"}).to_string()),
            Ok(json!({"query": "SELECT c.id FROM c; SELECT 1"}).to_string()),
        ]);
        let result = run(api(), &provider, "delete everything").await.unwrap();
        assert!(result.notes.iter().any(|n| n.code == "unsupported_query"));
        assert!(provider.conversations.lock().unwrap()[1][3]
            .content
            .contains("single SELECT"));
    }

    #[tokio::test]
    async fn any_shape_is_fine_inside_one_partition() {
        let provider = ScriptedAiProvider::answering(json!({
            "query": "SELECT VALUE AVG(c.total) FROM c WHERE c.tenantId = 'acme'",
            "partition_key_value": "acme"
        }));
        let result = run(api(), &provider, "average for acme").await.unwrap();
        assert_eq!(provider.calls(), 1);
        assert!(!result.notes.iter().any(|n| n.code == "unsupported_query"));
    }

    #[tokio::test]
    async fn drops_a_partition_key_value_the_query_does_not_use() {
        let provider = ScriptedAiProvider::answering(json!({
            "query": "SELECT * FROM c WHERE c.status = 'open'",
            "partition_key_value": "acme"
        }));
        let result = run(api(), &provider, "open").await.unwrap();
        assert_eq!(result.partition_key_value, None);
        assert!(result.notes.iter().any(|n| n.code == "cross_partition"));
    }

    #[tokio::test]
    async fn drops_partition_key_values_on_hierarchical_keys() {
        let api = api().with_container_json(json!({
            "partitionKey": {"paths": ["/tenantId", "/userId"]}
        }));
        let provider = ScriptedAiProvider::answering(json!({
            "query": "SELECT * FROM c WHERE c.tenantId = 'acme'",
            "partition_key_value": "acme"
        }));
        assert_eq!(
            run(api, &provider, "acme")
                .await
                .unwrap()
                .partition_key_value,
            None
        );
    }

    #[tokio::test]
    async fn still_generates_when_the_container_cannot_be_read() {
        let api = api()
            .with_container_json_error(AppError::Cosmos("403".to_string()))
            .with_query_error(AppError::Cosmos("403".to_string()));
        let provider = ScriptedAiProvider::answering(json!({"query": "SELECT * FROM c"}));

        let result = run(api, &provider, "everything").await.unwrap();

        let codes: Vec<&str> = result.notes.iter().map(|n| n.code).collect();
        assert_eq!(codes, vec!["container_unread", "sample_failed"]);
        assert_eq!(result.sampled_documents, 0);
    }

    #[tokio::test]
    async fn validates_the_request_before_calling_anything() {
        let provider = ScriptedAiProvider::default();
        for ask in ["   ".to_string(), "x".repeat(MAX_PROMPT_CHARS + 1)] {
            let err = run(api(), &provider, &ask).await.unwrap_err();
            assert!(matches!(err, AppError::InvalidInput(_)));
        }
        assert_eq!(provider.calls(), 0);
    }

    #[tokio::test]
    async fn provider_errors_propagate() {
        let provider = ScriptedAiProvider::new(vec![Err(AppError::Connection("401".to_string()))]);
        let err = run(api(), &provider, "x").await.unwrap_err();
        assert_eq!(err, AppError::Connection("401".to_string()));
    }
}
