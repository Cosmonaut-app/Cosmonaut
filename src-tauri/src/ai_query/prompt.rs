//! What the model is told, and how its answer is read back.

use serde::{Deserialize, Serialize};

use super::container::ContainerFacts;
use super::schema::SchemaSummary;
use crate::error::AppError;

/// One chat message, in the shape every chat-completions API accepts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct ChatMessage {
    pub role: &'static str,
    pub content: String,
}

impl ChatMessage {
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: "system",
            content: content.into(),
        }
    }

    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user",
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant",
            content: content.into(),
        }
    }
}

/// The rules the model writes under.
///
/// The cross-partition restrictions mirror [`crate::query_shape::classify`]:
/// a query outside them is rejected by this app before it ever reaches Cosmos
/// DB, so the model is told up front rather than corrected afterwards.
pub const SYSTEM_PROMPT: &str = r#"You write Azure Cosmos DB for NoSQL queries for a desktop query tool. Turn the user's request into one query that returns what they asked for while spending as few request units (RU) as possible.

Syntax:
- One read-only SELECT statement. The container alias is always c. No comments, no semicolon, no @parameters: inline literal values and escape single quotes as \'.
- Use the field names from the schema exactly as written, including case. Use bracket syntax for names that are not identifiers, e.g. c["first-name"]. Only use a field that is not in the schema if the user names it.

Performance:
- When the request names a value for the partition key, filter on it with = . That turns a fan-out across every partition into a single-partition query.
- Project only the fields the user asks about. Use SELECT * only when they want whole documents.
- Add TOP n when the user asks for a number of results, the latest/first items, or "some" items.
- Keep filtered and sorted properties bare: LOWER(c.x) = 'y' cannot use the index. For case-insensitive matches use STRINGEQUALS(c.x, 'y', true). Prefer STARTSWITH over CONTAINS when a prefix is enough.
- Do not filter or sort on paths excluded from the index.
- ORDER BY on more than one property only works with a composite index on exactly those paths. If none is listed, sort by one property.
- Time windows: c._ts is the last-modified time in epoch seconds. Compare it, or an ISO datetime string field, against a literal computed from the current time given below, so the index can seek. Do not call GetCurrentDateTime() or GetCurrentTimestamp() in a filter.
- For "how many" use SELECT VALUE COUNT(1). Use EXISTS or ARRAY_CONTAINS for array conditions instead of JOIN where they express the same thing.

This tool runs queries that span several partitions only in these shapes:
- plain filters and projections, including JOIN within a document
- SELECT VALUE COUNT(...), SUM(...), MIN(...) or MAX(...) with exactly one aggregate and no AVG
- SELECT <field> AS <alias>, COUNT(1) AS <alias> FROM c ... GROUP BY <field>, with exactly one grouping field and no ORDER BY
- SELECT DISTINCT VALUE <field>
- ORDER BY a single property, optionally with TOP n
No OFFSET/LIMIT. No JOIN together with aggregates or ORDER BY. If the request needs something outside these shapes and is not limited to one partition key value, write the closest query that fits and say what was left out.

Answer with a JSON object only:
{"query": "<the query>", "explanation": "<one or two plain sentences on what it returns and why it is cheap>", "partition_key_value": "<string value of the partition key the query is limited to, or null>"}
Set partition_key_value only when the container has a single partition key path, the query filters that path with = against one string literal, and the value appears in the query exactly as given."#;

/// Most characters accepted for a request. Long enough for a detailed ask;
/// short enough that a pasted document cannot run up the token bill.
pub const MAX_PROMPT_CHARS: usize = 2_000;

/// Most characters of the editor's current query passed along as context.
const MAX_CURRENT_QUERY_CHARS: usize = 4_000;

/// What the model is given about the container.
pub struct PromptContext<'a> {
    pub database: &'a str,
    pub container: &'a str,
    pub facts: Option<&'a ContainerFacts>,
    pub schema: &'a SchemaSummary,
    pub current_query: Option<&'a str>,
    /// The time "now" refers to, so relative windows become literals.
    pub now: chrono::DateTime<chrono::Utc>,
}

/// Builds the conversation for a request.
pub fn build_messages(context: &PromptContext<'_>, request: &str) -> Vec<ChatMessage> {
    let mut sections = vec![format!(
        "Container: {} / {}",
        context.database, context.container
    )];
    sections.push(match context.facts {
        Some(facts) => facts.describe(),
        None => "Partition key and indexing policy could not be read.".to_string(),
    });
    sections.push(format!(
        "Schema from {} sampled documents (field: type (documents containing it)):\n{}",
        context.schema.sampled_documents,
        context.schema.describe()
    ));
    sections.push(format!(
        "Current time: {} (epoch seconds {})",
        context
            .now
            .to_rfc3339_opts(chrono::SecondsFormat::Secs, true),
        context.now.timestamp()
    ));
    if let Some(current) = context
        .current_query
        .map(str::trim)
        .filter(|q| !q.is_empty())
    {
        let current: String = current.chars().take(MAX_CURRENT_QUERY_CHARS).collect();
        sections.push(format!(
            "Query currently in the editor (use it if the request refers to it):\n{current}"
        ));
    }
    sections.push(format!("Request: {}", request.trim()));

    vec![
        ChatMessage::system(SYSTEM_PROMPT),
        ChatMessage::user(sections.join("\n\n")),
    ]
}

/// The model's answer, before it is checked.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct GeneratedQuery {
    pub query: String,
    #[serde(default)]
    pub explanation: String,
    #[serde(default)]
    pub partition_key_value: Option<String>,
}

/// Reads the model's JSON answer.
///
/// JSON mode should make the content a bare object, but some deployments still
/// wrap it in a Markdown fence, so the outermost braces are taken either way.
pub fn parse_response(content: &str) -> Result<GeneratedQuery, AppError> {
    let start = content.find('{');
    let end = content.rfind('}');
    let json = match (start, end) {
        (Some(start), Some(end)) if start < end => &content[start..=end],
        _ => {
            return Err(AppError::Serialization(
                "The model did not return a query. Try rephrasing the request.".to_string(),
            ))
        }
    };

    let mut parsed: GeneratedQuery = serde_json::from_str(json).map_err(|e| {
        AppError::Serialization(format!("The model's answer could not be read ({e})."))
    })?;
    parsed.query = tidy_query(&parsed.query);
    parsed.explanation = parsed.explanation.trim().to_string();
    parsed.partition_key_value = parsed
        .partition_key_value
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());

    if parsed.query.is_empty() {
        return Err(AppError::Serialization(
            "The model returned an empty query. Try rephrasing the request.".to_string(),
        ));
    }
    Ok(parsed)
}

/// Drops the trailing semicolon and fence remnants models sometimes add.
fn tidy_query(query: &str) -> String {
    let trimmed = query.trim().trim_matches('`').trim();
    let trimmed = trimmed
        .strip_prefix("sql\n")
        .or_else(|| trimmed.strip_prefix("SQL\n"))
        .unwrap_or(trimmed);
    trimmed.trim().trim_end_matches(';').trim().to_string()
}

/// Asks the model to fix a query this app cannot use.
pub fn correction_message(problem: &str) -> ChatMessage {
    ChatMessage::user(format!(
        "That query cannot be used: {problem}. Rewrite it within the rules and answer with the \
         same JSON object."
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ai_query::schema::infer_schema;
    use chrono::TimeZone;
    use serde_json::json;

    fn now() -> chrono::DateTime<chrono::Utc> {
        chrono::Utc.with_ymd_and_hms(2026, 10, 2, 12, 0, 0).unwrap()
    }

    #[test]
    fn user_message_carries_container_schema_time_and_request() {
        let facts = ContainerFacts::from_container_json(&json!({
            "partitionKey": {"paths": ["/tenantId"]},
            "indexingPolicy": {"excludedPaths": [{"path": "/payload/*"}]}
        }));
        let schema = infer_schema(&[json!({"tenantId": "a", "status": "open"})]);
        let messages = build_messages(
            &PromptContext {
                database: "shop",
                container: "orders",
                facts: Some(&facts),
                schema: &schema,
                current_query: Some("SELECT * FROM c"),
                now: now(),
            },
            "  open orders for acme  ",
        );

        assert_eq!(messages.len(), 2);
        assert_eq!(messages[0].role, "system");
        assert_eq!(messages[0].content, SYSTEM_PROMPT);
        let user = &messages[1].content;
        assert!(user.contains("Container: shop / orders"));
        assert!(user.contains("Partition key: /tenantId"));
        assert!(user.contains("/payload/*"));
        assert!(user.contains("c.status: string (1/1)"));
        assert!(user.contains("2026-10-02T12:00:00Z"));
        assert!(user.contains(&now().timestamp().to_string()));
        assert!(user.contains("currently in the editor"));
        assert!(user.ends_with("Request: open orders for acme"));
    }

    #[test]
    fn says_so_when_the_container_could_not_be_read() {
        let schema = SchemaSummary::default();
        let messages = build_messages(
            &PromptContext {
                database: "d",
                container: "c",
                facts: None,
                schema: &schema,
                current_query: Some("   "),
                now: now(),
            },
            "x",
        );
        assert!(messages[1].content.contains("could not be read"));
        assert!(!messages[1].content.contains("currently in the editor"));
    }

    #[test]
    fn parses_a_bare_json_answer() {
        let parsed = parse_response(
            r#"{"query": "SELECT c.id FROM c WHERE c.tenantId = 'acme';", "explanation": " Cheap. ", "partition_key_value": "acme"}"#,
        )
        .unwrap();
        assert_eq!(parsed.query, "SELECT c.id FROM c WHERE c.tenantId = 'acme'");
        assert_eq!(parsed.explanation, "Cheap.");
        assert_eq!(parsed.partition_key_value.as_deref(), Some("acme"));
    }

    #[test]
    fn parses_a_fenced_answer_and_tolerates_missing_fields() {
        let parsed =
            parse_response("```json\n{\"query\": \"SELECT VALUE COUNT(1) FROM c\"}\n```").unwrap();
        assert_eq!(parsed.query, "SELECT VALUE COUNT(1) FROM c");
        assert_eq!(parsed.explanation, "");
        assert_eq!(parsed.partition_key_value, None);
    }

    #[test]
    fn strips_a_fence_inside_the_query_field() {
        let parsed = parse_response(
            r#"{"query": "```sql\nSELECT * FROM c\n```", "partition_key_value": "  "}"#,
        )
        .unwrap();
        assert_eq!(parsed.query, "SELECT * FROM c");
        assert_eq!(parsed.partition_key_value, None);
    }

    #[test]
    fn rejects_answers_without_a_query() {
        assert!(parse_response("I can't help with that.").is_err());
        assert!(parse_response(r#"{"query": "  "}"#).is_err());
        assert!(parse_response(r#"{"explanation": "no query"}"#).is_err());
    }
}
