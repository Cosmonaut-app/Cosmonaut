//! Where AI Query sends its requests, and the credential it signs them with.
//!
//! Stored the way connections are: the API key lives only in the Rust-side
//! store and never crosses to the webview, which only learns whether one is
//! saved.

use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

use crate::error::AppError;
use crate::models::AuthMode;

const STORE_FILE: &str = "ai_settings.json";
const STORE_KEY: &str = "settings";

/// The GA Azure OpenAI data-plane version, which supports JSON mode.
pub const DEFAULT_API_VERSION: &str = "2024-10-21";

/// The AI services a query can be generated with.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AiProviderKind {
    #[default]
    AzureOpenai,
}

/// Which Azure OpenAI API a request goes through.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AzureOpenAiApi {
    /// `/openai/deployments/<name>/chat/completions?api-version=...`.
    #[default]
    ChatCompletions,
    /// `/openai/v1/responses`, the only API some newer models are served on.
    /// The v1 path is versionless, so `api_version` is not sent.
    Responses,
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AiSettings {
    #[serde(default)]
    pub provider: AiProviderKind,
    /// Resource endpoint, e.g. `https://my-resource.openai.azure.com`.
    pub endpoint: String,
    /// The deployment name, which is not necessarily the model name.
    pub deployment: String,
    pub api_version: String,
    /// Settings saved before the Responses API was supported load as chat completions.
    #[serde(default)]
    pub api: AzureOpenAiApi,
    #[serde(default)]
    pub auth_mode: AuthMode,
    /// Empty under Entra ID.
    #[serde(default)]
    api_key: String,
}

/// The credential a request is signed with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AiCredential<'a> {
    ApiKey(&'a str),
    EntraId,
}

impl AiSettings {
    /// The only reader of the stored key, so a key left over from key mode
    /// cannot be sent once the settings switch to Entra ID.
    pub fn credential(&self) -> AiCredential<'_> {
        match self.auth_mode {
            AuthMode::Key => AiCredential::ApiKey(&self.api_key),
            AuthMode::EntraId => AiCredential::EntraId,
        }
    }

    #[cfg(test)]
    pub fn for_tests(auth_mode: AuthMode, api_key: &str) -> Self {
        Self {
            provider: AiProviderKind::AzureOpenai,
            endpoint: "https://res.openai.azure.com".to_string(),
            deployment: "gpt-4o".to_string(),
            api_version: DEFAULT_API_VERSION.to_string(),
            api: AzureOpenAiApi::ChatCompletions,
            auth_mode,
            api_key: api_key.to_string(),
        }
    }
}

// Hand-written so the key can never end up in a log line.
impl std::fmt::Debug for AiSettings {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiSettings")
            .field("provider", &self.provider)
            .field("endpoint", &self.endpoint)
            .field("deployment", &self.deployment)
            .field("api_version", &self.api_version)
            .field("api", &self.api)
            .field("auth_mode", &self.auth_mode)
            .field("has_api_key", &!self.api_key.is_empty())
            .finish()
    }
}

/// What the frontend may see of the settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct AiSettingsInfo {
    pub provider: AiProviderKind,
    pub endpoint: String,
    pub deployment: String,
    pub api_version: String,
    pub api: AzureOpenAiApi,
    pub auth_mode: AuthMode,
    pub has_api_key: bool,
}

impl From<&AiSettings> for AiSettingsInfo {
    fn from(settings: &AiSettings) -> Self {
        Self {
            provider: settings.provider,
            endpoint: settings.endpoint.clone(),
            deployment: settings.deployment.clone(),
            api_version: settings.api_version.clone(),
            api: settings.api,
            auth_mode: settings.auth_mode,
            has_api_key: !settings.api_key.is_empty(),
        }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct SaveAiSettingsRequest {
    #[serde(default)]
    pub provider: AiProviderKind,
    pub endpoint: String,
    pub deployment: String,
    #[serde(default)]
    pub api_version: Option<String>,
    #[serde(default)]
    pub api: AzureOpenAiApi,
    #[serde(default)]
    pub auth_mode: AuthMode,
    /// A new key. Blank keeps the saved one, so the form never has to show it.
    #[serde(default)]
    pub api_key: Option<String>,
}

impl SaveAiSettingsRequest {
    /// Validates the request and resolves it against what is already saved.
    pub fn into_settings(self, existing: Option<&AiSettings>) -> Result<AiSettings, AppError> {
        let endpoint = normalize_endpoint(&self.endpoint)?;
        let deployment = self.deployment.trim().to_string();
        if deployment.is_empty()
            || deployment.len() > 64
            || !deployment
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
        {
            return Err(AppError::InvalidInput(
                "Deployment name must be 1-64 letters, digits, '-', '_' or '.'.".to_string(),
            ));
        }

        let api_version = self
            .api_version
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .unwrap_or_else(|| DEFAULT_API_VERSION.to_string());
        if !is_api_version(&api_version) {
            return Err(AppError::InvalidInput(format!(
                "API version should look like {DEFAULT_API_VERSION} or 2025-04-01-preview."
            )));
        }

        let api_key = match self.auth_mode {
            AuthMode::EntraId => String::new(),
            AuthMode::Key => {
                let new_key = self
                    .api_key
                    .map(|k| k.trim().to_string())
                    .filter(|k| !k.is_empty());
                // Keep the old key only for the same resource. Pointing the
                // settings somewhere else must not ship the old key there.
                let kept = existing
                    .filter(|e| e.endpoint == endpoint && e.auth_mode == AuthMode::Key)
                    .map(|e| e.api_key.clone())
                    .filter(|k| !k.is_empty());
                new_key.or(kept).ok_or_else(|| {
                    AppError::InvalidInput(
                        "An API key is required for key authentication.".to_string(),
                    )
                })?
            }
        };

        Ok(AiSettings {
            provider: self.provider,
            endpoint,
            deployment,
            api_version,
            api: self.api,
            auth_mode: self.auth_mode,
            api_key,
        })
    }
}

/// Reduces whatever the user pasted to the resource's base URL.
///
/// The portal and Azure AI Foundry hand out several URLs for one resource: the
/// bare endpoint, the full chat-completions URL, a project URL
/// (`/api/projects/<name>`), the `/models` inference URL. Azure OpenAI is
/// served from the root of the same host in every case, so only the origin is
/// kept.
fn normalize_endpoint(value: &str) -> Result<String, AppError> {
    // Copying from a web page can bring along zero-width or non-breaking
    // spaces that `trim` does not remove.
    let cleaned: String = value
        .chars()
        .filter(|c| !c.is_whitespace() && !matches!(c, '\u{200B}'..='\u{200D}' | '\u{FEFF}'))
        .collect();
    let invalid = || {
        AppError::InvalidInput(format!(
            "Endpoint must be an https:// URL such as https://my-resource.openai.azure.com \
             (got {cleaned:?})."
        ))
    };

    let url = reqwest::Url::parse(&cleaned).map_err(|_| invalid())?;
    if url.scheme() != "https" {
        return Err(invalid());
    }
    let host = url
        .host_str()
        .filter(|h| !h.is_empty())
        .ok_or_else(invalid)?;
    Ok(match url.port() {
        Some(port) => format!("https://{host}:{port}"),
        None => format!("https://{host}"),
    })
}

fn is_api_version(value: &str) -> bool {
    let (date, suffix) = value.split_at(value.len().min(10));
    let date_ok = date.len() == 10
        && date.bytes().enumerate().all(|(i, b)| match i {
            4 | 7 => b == b'-',
            _ => b.is_ascii_digit(),
        });
    date_ok && (suffix.is_empty() || suffix == "-preview")
}

pub fn load<R: Runtime>(app: &AppHandle<R>) -> Result<Option<AiSettings>, AppError> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;
    Ok(store
        .get(STORE_KEY)
        .and_then(|value| serde_json::from_value(value).ok()))
}

pub fn save<R: Runtime>(app: &AppHandle<R>, settings: &AiSettings) -> Result<(), AppError> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;
    store.set(
        STORE_KEY,
        serde_json::to_value(settings).map_err(|e| AppError::Serialization(e.to_string()))?,
    );
    store.save().map_err(|e| AppError::Store(e.to_string()))
}

pub fn delete<R: Runtime>(app: &AppHandle<R>) -> Result<(), AppError> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;
    store.delete(STORE_KEY);
    store.save().map_err(|e| AppError::Store(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};

    fn request(auth_mode: AuthMode, api_key: Option<&str>) -> SaveAiSettingsRequest {
        SaveAiSettingsRequest {
            provider: AiProviderKind::AzureOpenai,
            endpoint: "https://res.openai.azure.com/".to_string(),
            deployment: "gpt-4o".to_string(),
            api_version: None,
            api: AzureOpenAiApi::ChatCompletions,
            auth_mode,
            api_key: api_key.map(str::to_string),
        }
    }

    fn mock_app() -> tauri::App<MockRuntime> {
        let mut context = mock_context(noop_assets());
        context.config_mut().identifier = format!("com.cosmonaut.test.{}", uuid::Uuid::new_v4());
        mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(context)
            .expect("mock app")
    }

    #[test]
    fn fills_in_defaults_and_normalizes_the_endpoint() {
        let settings = request(AuthMode::Key, Some(" k1 "))
            .into_settings(None)
            .unwrap();
        assert_eq!(settings.endpoint, "https://res.openai.azure.com");
        assert_eq!(settings.api_version, DEFAULT_API_VERSION);
        assert_eq!(settings.credential(), AiCredential::ApiKey("k1"));
    }

    #[test]
    fn accepts_a_pasted_completions_url() {
        let mut req = request(AuthMode::EntraId, None);
        req.endpoint = "https://res.cognitiveservices.azure.com/openai/deployments/gpt-4o/chat/completions?api-version=2024-10-21".to_string();
        assert_eq!(
            req.into_settings(None).unwrap().endpoint,
            "https://res.cognitiveservices.azure.com"
        );
    }

    #[test]
    fn keeps_only_the_origin_of_any_url_for_the_resource() {
        for (pasted, expected) in [
            (
                "https://res.openai.azure.com",
                "https://res.openai.azure.com",
            ),
            (
                "  HTTPS://Res.OpenAI.Azure.com/  ",
                "https://res.openai.azure.com",
            ),
            (
                "https://res.openai.azure.com/openai/v1/",
                "https://res.openai.azure.com",
            ),
            (
                "https://res.services.ai.azure.com/api/projects/my-project",
                "https://res.services.ai.azure.com",
            ),
            (
                "https://res.services.ai.azure.com/models",
                "https://res.services.ai.azure.com",
            ),
            (
                "\u{200B}https://res.openai.azure.com\u{00A0}",
                "https://res.openai.azure.com",
            ),
            ("https://localhost:8443/x", "https://localhost:8443"),
        ] {
            let mut req = request(AuthMode::EntraId, None);
            req.endpoint = pasted.to_string();
            assert_eq!(
                req.into_settings(None).unwrap().endpoint,
                expected,
                "{pasted:?}"
            );
        }
    }

    #[test]
    fn rejects_non_https_and_malformed_endpoints() {
        for endpoint in [
            "http://res.openai.azure.com",
            "res.openai.azure.com",
            "https://",
            "res.openai.azure.com/x",
            "ftp://res.com",
        ] {
            let mut req = request(AuthMode::EntraId, None);
            req.endpoint = endpoint.to_string();
            assert!(
                matches!(req.into_settings(None), Err(AppError::InvalidInput(_))),
                "{endpoint}"
            );
        }
    }

    #[test]
    fn validates_deployment_and_api_version() {
        let mut req = request(AuthMode::EntraId, None);
        req.deployment = "my deployment".to_string();
        assert!(req.into_settings(None).is_err());

        for (version, ok) in [
            ("2025-04-01-preview", true),
            ("2024-10-21", true),
            ("latest", false),
            ("2024-10-21-beta", false),
        ] {
            let mut req = request(AuthMode::EntraId, None);
            req.api_version = Some(version.to_string());
            assert_eq!(req.into_settings(None).is_ok(), ok, "{version}");
        }
    }

    #[test]
    fn key_mode_needs_a_key() {
        assert!(request(AuthMode::Key, None).into_settings(None).is_err());
        assert!(request(AuthMode::Key, Some("   "))
            .into_settings(None)
            .is_err());
    }

    #[test]
    fn a_blank_key_keeps_the_saved_one_for_the_same_endpoint_only() {
        let saved = request(AuthMode::Key, Some("old"))
            .into_settings(None)
            .unwrap();

        let kept = request(AuthMode::Key, None)
            .into_settings(Some(&saved))
            .unwrap();
        assert_eq!(kept.credential(), AiCredential::ApiKey("old"));

        let mut elsewhere = request(AuthMode::Key, None);
        elsewhere.endpoint = "https://other.openai.azure.com".to_string();
        assert!(elsewhere.into_settings(Some(&saved)).is_err());
    }

    #[test]
    fn entra_id_drops_the_key() {
        let saved = request(AuthMode::Key, Some("old"))
            .into_settings(None)
            .unwrap();
        let switched = request(AuthMode::EntraId, Some("typed anyway"))
            .into_settings(Some(&saved))
            .unwrap();
        assert_eq!(switched.credential(), AiCredential::EntraId);
        assert!(!AiSettingsInfo::from(&switched).has_api_key);
    }

    #[test]
    fn debug_output_hides_the_key() {
        let settings = request(AuthMode::Key, Some("super-secret"))
            .into_settings(None)
            .unwrap();
        let printed = format!("{settings:?}");
        assert!(!printed.contains("super-secret"));
        assert!(printed.contains("has_api_key: true"));
    }

    #[test]
    fn info_never_serializes_the_key() {
        let settings = request(AuthMode::Key, Some("super-secret"))
            .into_settings(None)
            .unwrap();
        let json = serde_json::to_string(&AiSettingsInfo::from(&settings)).unwrap();
        assert!(!json.contains("super-secret"));
        assert!(json.contains("\"provider\":\"azure_openai\""));
        assert!(json.contains("\"has_api_key\":true"));
    }

    #[test]
    fn settings_saved_before_the_api_choice_load_as_chat_completions() {
        let old: AiSettings = serde_json::from_value(serde_json::json!({
            "provider": "azure_openai",
            "endpoint": "https://res.openai.azure.com",
            "deployment": "gpt-4o",
            "api_version": "2024-10-21",
            "auth_mode": "entra_id"
        }))
        .unwrap();
        assert_eq!(old.api, AzureOpenAiApi::ChatCompletions);
    }

    #[test]
    fn the_api_choice_is_saved_and_exposed() {
        let mut req = request(AuthMode::EntraId, None);
        req.api = AzureOpenAiApi::Responses;
        let settings = req.into_settings(None).unwrap();
        assert_eq!(settings.api, AzureOpenAiApi::Responses);
        let json = serde_json::to_value(AiSettingsInfo::from(&settings)).unwrap();
        assert_eq!(json["api"], "responses");
    }

    #[test]
    fn store_roundtrip_and_delete() {
        let app = mock_app();
        let handle = app.handle();
        assert_eq!(load(handle).unwrap(), None);

        let settings = request(AuthMode::Key, Some("k"))
            .into_settings(None)
            .unwrap();
        save(handle, &settings).unwrap();
        assert_eq!(load(handle).unwrap(), Some(settings));

        delete(handle).unwrap();
        assert_eq!(load(handle).unwrap(), None);
    }
}
