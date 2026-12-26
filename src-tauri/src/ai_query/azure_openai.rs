//! Requests to an Azure OpenAI deployment, over Chat Completions or the
//! Responses API.
//!
//! Request building and response reading are plain functions so they can be
//! tested without a network; [`complete`] only glues them to HTTP.

use once_cell::sync::Lazy;

use super::prompt::ChatMessage;
use super::settings::{AiCredential, AiSettings, AzureOpenAiApi};
use crate::error::AppError;

/// Generation can take a while on a busy deployment, well past the 30 seconds
/// the Cosmos DB client allows.
static HTTP_CLIENT: Lazy<reqwest::Client> = Lazy::new(|| {
    reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(90))
        .build()
        .expect("Failed to create Azure OpenAI HTTP client")
});

/// The URL the configured API is served at.
pub fn request_url(settings: &AiSettings) -> String {
    match settings.api {
        AzureOpenAiApi::ChatCompletions => format!(
            "{}/openai/deployments/{}/chat/completions?api-version={}",
            settings.endpoint, settings.deployment, settings.api_version
        ),
        AzureOpenAiApi::Responses => format!("{}/openai/v1/responses", settings.endpoint),
    }
}

/// The request body. Temperature and token limits are left at the deployment's
/// defaults: reasoning models reject both, and JSON mode keeps answers short.
pub fn request_body(settings: &AiSettings, messages: &[ChatMessage]) -> serde_json::Value {
    match settings.api {
        AzureOpenAiApi::ChatCompletions => serde_json::json!({
            "messages": messages,
            "response_format": { "type": "json_object" },
        }),
        // The v1 route names the deployment in the body rather than the path.
        // `store: false` keeps the conversation, which carries the container's
        // field names, from being retained server side.
        AzureOpenAiApi::Responses => serde_json::json!({
            "model": settings.deployment,
            "input": messages,
            "text": { "format": { "type": "json_object" } },
            "store": false,
        }),
    }
}

/// Reads a response, turning failures into messages that say what to change.
pub fn read_response(settings: &AiSettings, status: u16, body: &str) -> Result<String, AppError> {
    let json: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);

    if !(200..300).contains(&status) {
        return Err(service_error(settings, status, &json));
    }

    match settings.api {
        AzureOpenAiApi::ChatCompletions => read_chat_completion(&json),
        AzureOpenAiApi::Responses => read_responses_output(&json),
    }
}

fn service_error(settings: &AiSettings, status: u16, json: &serde_json::Value) -> AppError {
    let service_message = json["error"]["message"]
        .as_str()
        .map(str::trim)
        .filter(|m| !m.is_empty())
        .unwrap_or("no details");
    let advice = match status {
        401 => match settings.credential() {
            AiCredential::ApiKey(_) => "Check the API key in AI settings.".to_string(),
            AiCredential::EntraId => "Run 'az login' and try again.".to_string(),
        },
        403 => match settings.credential() {
            AiCredential::EntraId => "Your account needs the 'Cognitive Services OpenAI User' \
                                      role on the Azure OpenAI resource."
                .to_string(),
            AiCredential::ApiKey(_) => {
                "The resource refused the request; check its network rules.".to_string()
            }
        },
        // A missing deployment comes back as `DeploymentNotFound`. A bare
        // "Resource not found" means the URL itself was not recognised.
        404 if json["error"]["code"].as_str() == Some("DeploymentNotFound") => format!(
            "No deployment named '{}' at {}. Use the deployment name from Azure AI Foundry, \
             which can differ from the model name.",
            settings.deployment, settings.endpoint
        ),
        // For chat completions that is, in practice, an API version the
        // service does not have, often the model's version typed into the field.
        404 => match settings.api {
            AzureOpenAiApi::ChatCompletions => format!(
                "Azure OpenAI does not recognise API version '{}'. This is the API version, not \
                 the model version; clear the field in AI settings to use {}.",
                settings.api_version,
                super::settings::DEFAULT_API_VERSION
            ),
            AzureOpenAiApi::Responses => format!(
                "{} does not serve the Responses API at /openai/v1. Switch AI settings to Chat \
                 Completions.",
                settings.endpoint
            ),
        },
        429 => "The deployment is rate limited. Wait a moment and try again.".to_string(),
        _ => String::new(),
    };
    let message = format!("Azure OpenAI returned {status} ({service_message}). {advice}");
    AppError::Connection(message.trim_end().to_string())
}

fn content_filtered() -> AppError {
    AppError::InvalidInput(
        "Azure OpenAI's content filter blocked the answer. Try rephrasing the request.".to_string(),
    )
}

fn declined(refusal: &str) -> AppError {
    AppError::InvalidInput(format!("The model declined: {refusal}"))
}

fn empty_answer() -> AppError {
    AppError::Serialization("Azure OpenAI returned an empty answer.".to_string())
}

fn read_chat_completion(json: &serde_json::Value) -> Result<String, AppError> {
    let choice = &json["choices"][0];
    if choice["finish_reason"].as_str() == Some("content_filter") {
        return Err(content_filtered());
    }
    if let Some(refusal) = choice["message"]["refusal"]
        .as_str()
        .filter(|r| !r.is_empty())
    {
        return Err(declined(refusal));
    }

    choice["message"]["content"]
        .as_str()
        .map(str::to_string)
        .filter(|c| !c.trim().is_empty())
        .ok_or_else(empty_answer)
}

/// Collects the answer text from a Responses API result.
///
/// `output` interleaves reasoning items with the message; only `output_text`
/// parts of `message` items are the answer.
fn read_responses_output(json: &serde_json::Value) -> Result<String, AppError> {
    match json["status"].as_str() {
        Some("incomplete") => {
            return Err(match json["incomplete_details"]["reason"].as_str() {
                Some("content_filter") => content_filtered(),
                Some("max_output_tokens") => AppError::Serialization(
                    "The model ran out of output tokens before answering. Try a shorter \
                         request."
                        .to_string(),
                ),
                other => AppError::Serialization(format!(
                    "Azure OpenAI stopped before answering ({}).",
                    other.unwrap_or("no reason given")
                )),
            })
        }
        Some("failed") => {
            return Err(AppError::Connection(format!(
                "Azure OpenAI could not answer: {}",
                json["error"]["message"].as_str().unwrap_or("no details")
            )))
        }
        _ => {}
    }

    let mut text = String::new();
    let parts = json["output"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|item| item["type"] == "message")
        .filter_map(|item| item["content"].as_array())
        .flatten();
    for part in parts {
        match part["type"].as_str() {
            Some("output_text") => text.push_str(part["text"].as_str().unwrap_or_default()),
            Some("refusal") => {
                return Err(declined(
                    part["refusal"].as_str().unwrap_or("no reason given"),
                ))
            }
            _ => {}
        }
    }

    if text.trim().is_empty() {
        Err(empty_answer())
    } else {
        Ok(text)
    }
}

/// Sends `messages` to the configured deployment and returns the answer text.
pub async fn complete(settings: &AiSettings, messages: &[ChatMessage]) -> Result<String, AppError> {
    let mut request = HTTP_CLIENT
        .post(request_url(settings))
        .json(&request_body(settings, messages));

    request = match settings.credential() {
        AiCredential::ApiKey(key) => request.header("api-key", key),
        AiCredential::EntraId => {
            let token = crate::auth::azure_openai_credential()
                .access_token()
                .await?;
            request.bearer_auth(token.secret())
        }
    };

    let response = request.send().await.map_err(|e| {
        AppError::Connection(format!(
            "Could not reach Azure OpenAI at {}: {}",
            settings.endpoint,
            if e.is_timeout() {
                "the request timed out".to_string()
            } else {
                e.to_string()
            }
        ))
    })?;
    let status = response.status().as_u16();
    let body = response.text().await.map_err(|e| {
        AppError::Connection(format!("Could not read the Azure OpenAI response: {e}"))
    })?;
    read_response(settings, status, &body)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::models::AuthMode;
    use serde_json::json;

    fn key_settings() -> AiSettings {
        AiSettings::for_tests(AuthMode::Key, "k")
    }

    #[test]
    fn builds_the_deployment_url() {
        assert_eq!(
            request_url(&key_settings()),
            "https://res.openai.azure.com/openai/deployments/gpt-4o/chat/completions?api-version=2024-10-21"
        );
    }

    #[test]
    fn asks_for_json_and_sends_messages_in_order() {
        let body = request_body(
            &key_settings(),
            &[ChatMessage::system("s"), ChatMessage::user("u")],
        );
        assert_eq!(body["response_format"], json!({"type": "json_object"}));
        assert_eq!(
            body["messages"],
            json!([{"role": "system", "content": "s"}, {"role": "user", "content": "u"}])
        );
        assert!(body.get("temperature").is_none());
    }

    #[test]
    fn returns_the_first_choice() {
        let body = json!({
            "choices": [{"message": {"role": "assistant", "content": "{\"query\":\"x\"}"}, "finish_reason": "stop"}]
        });
        assert_eq!(
            read_response(&key_settings(), 200, &body.to_string()).unwrap(),
            "{\"query\":\"x\"}"
        );
    }

    #[test]
    fn explains_common_failures() {
        let err = |settings: &AiSettings, status: u16| {
            read_response(settings, status, r#"{"error": {"message": "nope"}}"#)
                .unwrap_err()
                .to_string()
        };
        let entra = AiSettings::for_tests(AuthMode::EntraId, "");

        assert!(err(&key_settings(), 401).contains("API key"));
        assert!(err(&entra, 401).contains("az login"));
        assert!(err(&entra, 403).contains("Cognitive Services OpenAI User"));
        let unknown_version = err(&key_settings(), 404);
        assert!(unknown_version.contains("API version '2024-10-21'"));
        assert!(unknown_version.contains("nope"));
        assert!(err(&key_settings(), 429).contains("rate limited"));
        assert!(err(&key_settings(), 500).contains("returned 500 (nope)"));
    }

    #[test]
    fn tells_a_missing_deployment_from_an_unknown_api_version() {
        let missing = read_response(
            &key_settings(),
            404,
            r#"{"error": {"code": "DeploymentNotFound", "message": "The API deployment for this resource does not exist."}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(
            missing.contains("No deployment named 'gpt-4o'"),
            "{missing}"
        );

        // What the service actually returns for an api-version it does not have.
        let unknown = read_response(
            &key_settings(),
            404,
            r#"{"error":{"code":"404","message": "Resource not found"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(unknown.contains("not the model version"), "{unknown}");
        assert!(!unknown.contains("No deployment"), "{unknown}");
    }

    #[test]
    fn tolerates_error_bodies_that_are_not_json() {
        let err = read_response(&key_settings(), 502, "<html>bad gateway</html>").unwrap_err();
        assert!(err.to_string().contains("returned 502 (no details)"));
    }

    #[test]
    fn reports_filtered_refused_and_empty_answers() {
        let filtered =
            json!({"choices": [{"message": {"content": null}, "finish_reason": "content_filter"}]});
        assert!(read_response(&key_settings(), 200, &filtered.to_string())
            .unwrap_err()
            .to_string()
            .contains("content filter"));

        let refused = json!({"choices": [{"message": {"content": null, "refusal": "no"}}]});
        assert!(read_response(&key_settings(), 200, &refused.to_string())
            .unwrap_err()
            .to_string()
            .contains("declined"));

        let empty = json!({"choices": []});
        assert!(read_response(&key_settings(), 200, &empty.to_string()).is_err());
    }

    fn responses_settings() -> AiSettings {
        let mut settings = AiSettings::for_tests(AuthMode::EntraId, "");
        settings.api = AzureOpenAiApi::Responses;
        settings
    }

    #[test]
    fn responses_requests_go_to_the_versionless_v1_route() {
        let settings = responses_settings();
        assert_eq!(
            request_url(&settings),
            "https://res.openai.azure.com/openai/v1/responses"
        );
        let body = request_body(
            &settings,
            &[ChatMessage::system("s"), ChatMessage::user("u")],
        );
        assert_eq!(body["model"], "gpt-4o");
        assert_eq!(body["text"]["format"], json!({"type": "json_object"}));
        assert_eq!(body["store"], false);
        assert_eq!(
            body["input"],
            json!([{"role": "system", "content": "s"}, {"role": "user", "content": "u"}])
        );
        assert!(body.get("messages").is_none());
    }

    #[test]
    fn reads_the_message_text_past_reasoning_items() {
        // Shape returned by a reasoning deployment on /openai/v1/responses.
        let body = json!({
            "status": "completed",
            "output": [
                {"type": "reasoning", "content": [], "encrypted_content": "x"},
                {"type": "message", "role": "assistant", "content": [
                    {"type": "output_text", "annotations": [], "text": "{\"query\":"},
                    {"type": "output_text", "annotations": [], "text": "\"SELECT 1\"}"}
                ]}
            ]
        });
        assert_eq!(
            read_response(&responses_settings(), 200, &body.to_string()).unwrap(),
            "{\"query\":\"SELECT 1\"}"
        );
    }

    #[test]
    fn reports_incomplete_refused_and_empty_responses() {
        let read = |body: serde_json::Value| {
            read_response(&responses_settings(), 200, &body.to_string())
                .unwrap_err()
                .to_string()
        };
        assert!(read(
            json!({"status": "incomplete", "incomplete_details": {"reason": "content_filter"}})
        )
        .contains("content filter"));
        assert!(read(
            json!({"status": "incomplete", "incomplete_details": {"reason": "max_output_tokens"}})
        )
        .contains("output tokens"));
        assert!(read(json!({"status": "failed", "error": {"message": "boom"}})).contains("boom"));
        assert!(read(json!({"status": "completed", "output": [
            {"type": "message", "content": [{"type": "refusal", "refusal": "no"}]}
        ]}))
        .contains("declined: no"));
        assert!(
            read(json!({"status": "completed", "output": [{"type": "reasoning"}]}))
                .contains("empty answer")
        );
    }

    #[test]
    fn a_bare_404_on_responses_points_at_the_api_choice() {
        let err = read_response(
            &responses_settings(),
            404,
            r#"{"error":{"code":"404","message": "Resource not found"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(err.contains("Responses API"), "{err}");

        let missing = read_response(
            &responses_settings(),
            404,
            r#"{"error":{"code":"DeploymentNotFound","message":"nope"}}"#,
        )
        .unwrap_err()
        .to_string();
        assert!(missing.contains("No deployment named"), "{missing}");
    }
}
