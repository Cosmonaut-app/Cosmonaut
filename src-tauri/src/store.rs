use crate::error::AppError;
#[cfg(test)]
use crate::models::AuthMode;
use crate::models::{ConnectionInfo, ConnectionProfile, SavedQuery};
use tauri::{AppHandle, Runtime};
use tauri_plugin_store::StoreExt;

const STORE_FILE: &str = "connections.json";
const STORE_KEY: &str = "connections";
const SAVED_QUERIES_FILE: &str = "saved_queries.json";
const SAVED_QUERIES_KEY: &str = "saved_queries";

pub fn list_connections<R: Runtime>(app: &AppHandle<R>) -> Result<Vec<ConnectionInfo>, AppError> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;

    let profiles = get_profiles_from_store(&store);
    Ok(profiles.iter().map(ConnectionInfo::from).collect())
}

pub fn get_connection<R: Runtime>(
    app: &AppHandle<R>,
    id: &str,
) -> Result<ConnectionProfile, AppError> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;

    let profiles = get_profiles_from_store(&store);
    profiles
        .into_iter()
        .find(|p| p.id == id)
        .ok_or_else(|| AppError::NotFound(format!("Connection '{}' not found", id)))
}

pub fn save_connection<R: Runtime>(
    app: &AppHandle<R>,
    profile: ConnectionProfile,
) -> Result<(), AppError> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;

    let mut profiles = get_profiles_from_store(&store);

    if let Some(existing) = profiles.iter_mut().find(|p| p.id == profile.id) {
        *existing = profile;
    } else {
        profiles.push(profile);
    }

    store.set(
        STORE_KEY,
        serde_json::to_value(&profiles).map_err(|e| AppError::Serialization(e.to_string()))?,
    );
    store.save().map_err(|e| AppError::Store(e.to_string()))?;

    Ok(())
}

pub fn delete_connection<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<(), AppError> {
    let store = app
        .store(STORE_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;

    let mut profiles = get_profiles_from_store(&store);
    profiles.retain(|p| p.id != id);

    store.set(
        STORE_KEY,
        serde_json::to_value(&profiles).map_err(|e| AppError::Serialization(e.to_string()))?,
    );
    store.save().map_err(|e| AppError::Store(e.to_string()))?;

    Ok(())
}

pub fn list_saved_queries(
    app: &AppHandle<impl Runtime>,
    connection_id: &str,
) -> Result<Vec<SavedQuery>, AppError> {
    let store = app
        .store(SAVED_QUERIES_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;

    let queries = get_saved_queries_from_store(&store);
    Ok(queries
        .into_iter()
        .filter(|q| q.connection_id == connection_id)
        .collect())
}

pub fn save_saved_query<R: Runtime>(
    app: &AppHandle<R>,
    query: SavedQuery,
) -> Result<SavedQuery, AppError> {
    let store = app
        .store(SAVED_QUERIES_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;

    let mut queries = get_saved_queries_from_store(&store);
    if let Some(existing) = queries.iter_mut().find(|q| q.id == query.id) {
        *existing = query.clone();
    } else {
        queries.push(query.clone());
    }

    store.set(
        SAVED_QUERIES_KEY,
        serde_json::to_value(&queries).map_err(|e| AppError::Serialization(e.to_string()))?,
    );
    store.save().map_err(|e| AppError::Store(e.to_string()))?;

    Ok(query)
}

pub fn delete_saved_query<R: Runtime>(app: &AppHandle<R>, id: &str) -> Result<(), AppError> {
    let store = app
        .store(SAVED_QUERIES_FILE)
        .map_err(|e| AppError::Store(e.to_string()))?;

    let mut queries = get_saved_queries_from_store(&store);
    queries.retain(|q| q.id != id);

    store.set(
        SAVED_QUERIES_KEY,
        serde_json::to_value(&queries).map_err(|e| AppError::Serialization(e.to_string()))?,
    );
    store.save().map_err(|e| AppError::Store(e.to_string()))?;

    Ok(())
}

fn get_profiles_from_store<R: tauri::Runtime>(
    store: &tauri_plugin_store::Store<R>,
) -> Vec<ConnectionProfile> {
    store
        .get(STORE_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

fn get_saved_queries_from_store<R: tauri::Runtime>(
    store: &tauri_plugin_store::Store<R>,
) -> Vec<SavedQuery> {
    store
        .get(SAVED_QUERIES_KEY)
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tauri::test::{mock_builder, mock_context, noop_assets, MockRuntime};

    fn mock_app() -> tauri::App<MockRuntime> {
        mock_builder()
            .plugin(tauri_plugin_store::Builder::default().build())
            .build(mock_context(noop_assets()))
            .expect("failed to create mock tauri app")
    }

    fn test_profile(id: &str, name: &str, endpoint: &str, key: &str) -> ConnectionProfile {
        ConnectionProfile {
            id: id.to_string(),
            name: name.to_string(),
            endpoint: endpoint.to_string(),
            key: key.to_string(),
            auth_mode: AuthMode::Key,
            decryption_profile: None,
            azure_resource: None,
        }
    }

    fn test_query(id: &str, connection_id: &str, name: &str, sql: &str) -> SavedQuery {
        SavedQuery {
            id: id.to_string(),
            name: name.to_string(),
            query: sql.to_string(),
            connection_id: connection_id.to_string(),
            database: Some("db1".to_string()),
            container: Some("c1".to_string()),
            created_at: "2026-02-10T00:00:00Z".to_string(),
        }
    }

    #[test]
    fn test_connection_profile_crud_roundtrip() {
        let app = mock_app();
        let handle = app.handle();

        let p1 = test_profile(
            "conn-1",
            "Primary",
            "https://acct.documents.azure.com:443/",
            "key-1",
        );

        save_connection(handle, p1.clone()).expect("save profile");
        let listed = list_connections(handle).expect("list connections");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, "conn-1");
        assert_eq!(listed[0].name, "Primary");
        assert_eq!(listed[0].endpoint, "https://acct.documents.azure.com:443/");

        let loaded = get_connection(handle, "conn-1").expect("load connection");
        assert_eq!(loaded.id, p1.id);
        assert_eq!(loaded.name, p1.name);
        assert_eq!(loaded.endpoint, p1.endpoint);
        assert_eq!(loaded.key, p1.key);

        let updated = test_profile(
            "conn-1",
            "Primary Updated",
            "https://acct.documents.azure.com:443/",
            "key-2",
        );
        save_connection(handle, updated.clone()).expect("update profile");
        let loaded_updated = get_connection(handle, "conn-1").expect("load updated");
        assert_eq!(loaded_updated.name, "Primary Updated");
        assert_eq!(loaded_updated.key, "key-2");

        delete_connection(handle, "conn-1").expect("delete profile");
        assert!(list_connections(handle)
            .expect("list post-delete")
            .is_empty());
        assert!(matches!(
            get_connection(handle, "conn-1"),
            Err(AppError::NotFound(_))
        ));
    }

    #[test]
    fn test_saved_queries_crud_and_filtering() {
        let app = mock_app();
        let handle = app.handle();

        let q1 = test_query(
            "q1",
            "conn-1",
            "By tenant",
            "SELECT * FROM c WHERE c.tenant='t1'",
        );
        let q2 = test_query("q2", "conn-2", "All", "SELECT * FROM c");

        save_saved_query(handle, q1.clone()).expect("save q1");
        save_saved_query(handle, q2.clone()).expect("save q2");

        let conn1_queries = list_saved_queries(handle, "conn-1").expect("list conn-1");
        assert_eq!(conn1_queries.len(), 1);
        assert_eq!(conn1_queries[0].id, "q1");

        let mut q1_updated = q1.clone();
        q1_updated.name = "By tenant updated".to_string();
        save_saved_query(handle, q1_updated.clone()).expect("update q1");
        let conn1_after_update = list_saved_queries(handle, "conn-1").expect("list conn-1");
        assert_eq!(conn1_after_update.len(), 1);
        assert_eq!(conn1_after_update[0].name, "By tenant updated");

        delete_saved_query(handle, "q1").expect("delete q1");
        assert!(list_saved_queries(handle, "conn-1")
            .expect("list conn-1 after delete")
            .is_empty());
        assert_eq!(
            list_saved_queries(handle, "conn-2")
                .expect("list conn-2 after delete")
                .len(),
            1
        );
    }

    #[test]
    fn test_deserialize_helpers_tolerate_invalid_store_payloads() {
        let app = mock_app();
        let handle = app.handle();

        let conn_store = handle.store(STORE_FILE).expect("connection store");
        conn_store.set(STORE_KEY, serde_json::json!({"not":"an-array"}));
        assert!(get_profiles_from_store(&conn_store).is_empty());

        let query_store = handle
            .store(SAVED_QUERIES_FILE)
            .expect("saved queries store");
        query_store.set(SAVED_QUERIES_KEY, serde_json::json!("bad-payload"));
        assert!(get_saved_queries_from_store(&query_store).is_empty());
    }
}
