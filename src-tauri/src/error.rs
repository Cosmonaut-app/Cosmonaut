//! Application error types for the Cosmonaut Cosmos DB Explorer.
//!
//! This module defines a unified error type that can be serialized to JSON
//! for the frontend and converted from various underlying error types.

use serde::Serialize;

/// Application-wide error type.
///
/// All errors in the application are converted to this type, which can be
/// serialized to JSON for the Tauri frontend. Each variant represents a
/// different category of error.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AppError {
    /// Network or authentication errors when connecting to Cosmos DB.
    #[error("Connection error: {0}")]
    Connection(String),

    /// Errors from Cosmos DB operations (queries, CRUD, etc.).
    #[error("Cosmos DB error: {0}")]
    Cosmos(String),

    /// Errors from the local storage system (connection profiles, saved queries).
    #[error("Store error: {0}")]
    Store(String),

    /// Resource not found (connection, document, etc.).
    #[error("Not found: {0}")]
    NotFound(String),

    /// JSON serialization/deserialization errors.
    #[error("Serialization error: {0}")]
    Serialization(String),

    /// Invalid user input (validation failures).
    #[error("Invalid input: {0}")]
    InvalidInput(String),
}

impl AppError {
    /// The same kind of error with `note` added to the end of its message.
    pub fn with_note(self, note: &str) -> Self {
        let add = |message: String| format!("{message} {note}");
        match self {
            AppError::Connection(m) => AppError::Connection(add(m)),
            AppError::Cosmos(m) => AppError::Cosmos(add(m)),
            AppError::Store(m) => AppError::Store(add(m)),
            AppError::NotFound(m) => AppError::NotFound(add(m)),
            AppError::Serialization(m) => AppError::Serialization(add(m)),
            AppError::InvalidInput(m) => AppError::InvalidInput(add(m)),
        }
    }
}

impl Serialize for AppError {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: serde::Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl From<azure_core::Error> for AppError {
    fn from(err: azure_core::Error) -> Self {
        AppError::Cosmos(err.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(err: serde_json::Error) -> Self {
        AppError::Serialization(err.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::error::Error;

    #[test]
    fn test_app_error_display() {
        let error = AppError::Connection("Failed to connect".to_string());
        assert_eq!(error.to_string(), "Connection error: Failed to connect");

        let error = AppError::Cosmos("Invalid query".to_string());
        assert_eq!(error.to_string(), "Cosmos DB error: Invalid query");

        let error = AppError::Store("Failed to save".to_string());
        assert_eq!(error.to_string(), "Store error: Failed to save");

        let error = AppError::NotFound("Resource not found".to_string());
        assert_eq!(error.to_string(), "Not found: Resource not found");

        let error = AppError::Serialization("Invalid JSON".to_string());
        assert_eq!(error.to_string(), "Serialization error: Invalid JSON");

        let error = AppError::InvalidInput("Missing field".to_string());
        assert_eq!(error.to_string(), "Invalid input: Missing field");
    }

    #[test]
    fn test_app_error_serialization() {
        let error = AppError::Cosmos("Request failed".to_string());
        let serialized = serde_json::to_string(&error).unwrap();
        assert!(serialized.contains("Cosmos DB error: Request failed"));
    }

    #[test]
    fn test_app_error_serialization_all_variants() {
        let variants = vec![
            AppError::Connection("conn".to_string()),
            AppError::Cosmos("cosmos".to_string()),
            AppError::Store("store".to_string()),
            AppError::NotFound("notfound".to_string()),
            AppError::Serialization("serial".to_string()),
            AppError::InvalidInput("invalid".to_string()),
        ];

        for error in variants {
            let serialized = serde_json::to_string(&error).unwrap();
            assert!(!serialized.is_empty());
            // Should be a JSON string
            assert!(serialized.starts_with('"'));
            assert!(serialized.ends_with('"'));
        }
    }

    #[test]
    fn test_serde_json_error_conversion() {
        let json_str = "{invalid json}";
        let result: Result<serde_json::Value, serde_json::Error> = serde_json::from_str(json_str);

        if let Err(err) = result {
            let app_error: AppError = err.into();
            assert!(matches!(app_error, AppError::Serialization(_)));
            assert!(app_error.to_string().contains("Serialization error"));
        }
    }

    #[test]
    fn test_serde_json_error_conversion_unexpected_eof() {
        let json_str = "{\"incomplete\"";
        let result: Result<serde_json::Value, serde_json::Error> = serde_json::from_str(json_str);

        if let Err(err) = result {
            let app_error: AppError = err.into();
            assert!(matches!(app_error, AppError::Serialization(_)));
        }
    }

    #[test]
    fn test_error_variants() {
        let errors = vec![
            AppError::Connection("test".to_string()),
            AppError::Cosmos("test".to_string()),
            AppError::Store("test".to_string()),
            AppError::NotFound("test".to_string()),
            AppError::Serialization("test".to_string()),
            AppError::InvalidInput("test".to_string()),
        ];

        for error in errors {
            // Ensure all variants can be created and displayed
            assert!(!error.to_string().is_empty());
        }
    }

    #[test]
    fn test_error_debug_format() {
        let error = AppError::Cosmos("Test error".to_string());
        let debug_str = format!("{:?}", error);
        assert!(debug_str.contains("Cosmos"));
        assert!(debug_str.contains("Test error"));
    }

    #[test]
    fn test_error_debug_format_all_variants() {
        let variants = vec![
            ("Connection", AppError::Connection("msg".to_string())),
            ("Cosmos", AppError::Cosmos("msg".to_string())),
            ("Store", AppError::Store("msg".to_string())),
            ("NotFound", AppError::NotFound("msg".to_string())),
            ("Serialization", AppError::Serialization("msg".to_string())),
            ("InvalidInput", AppError::InvalidInput("msg".to_string())),
        ];

        for (name, error) in variants {
            let debug_str = format!("{:?}", error);
            assert!(
                debug_str.contains(name),
                "Debug should contain variant name: {}",
                name
            );
        }
    }

    #[test]
    fn test_error_with_empty_message() {
        let error = AppError::Cosmos("".to_string());
        assert_eq!(error.to_string(), "Cosmos DB error: ");
    }

    #[test]
    fn test_error_with_special_characters() {
        let error = AppError::Cosmos("Error with \"quotes\" and 'apostrophes'".to_string());
        let serialized = serde_json::to_string(&error).unwrap();
        assert!(serialized.contains("quotes"));
    }

    #[test]
    fn test_error_with_unicode() {
        let error = AppError::Cosmos("日本語エラー".to_string());
        assert!(error.to_string().contains("日本語"));
    }

    #[test]
    fn test_error_with_newlines() {
        let error = AppError::Store("Line 1\nLine 2\nLine 3".to_string());
        let display = error.to_string();
        assert!(display.contains("Line 1"));
        assert!(display.contains("Line 2"));
    }

    #[test]
    fn test_error_is_std_error() {
        let error = AppError::Cosmos("test".to_string());
        // Verify it implements std::error::Error via thiserror
        let _: &dyn std::error::Error = &error;
    }

    #[test]
    fn test_error_source() {
        let error = AppError::Cosmos("test".to_string());
        // thiserror errors without #[source] return None
        assert!(error.source().is_none());
    }
}
