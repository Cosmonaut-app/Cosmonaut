mod ai_query;
mod always_encrypted;
mod auth;
mod azure_cli;
mod azure_monitor;
mod commands;
mod cosmos;
mod cosmos_api;
mod dashboard;
mod emulator;
mod error;
#[cfg(test)]
mod fake_cosmos_api;
mod jobs;
mod load_advisor;
mod metric_catalog;
mod models;
mod query_shape;
mod rest_api;
mod sample_api;
mod store;
mod window;

#[cfg(test)]
mod tests;

use std::sync::Arc;

use cosmos::CosmosClientCache;
use cosmos_api::{LiveCosmosApi, SharedCosmosApi};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    // Commands reach Azure only through the managed `SharedCosmosApi`, so the
    // whole data plane can be swapped for a fake in tests.
    let clients = Arc::new(CosmosClientCache::new());
    // The live data plane, wrapped so a "Sample data" connection is served from
    // the built-in read-only dataset instead of Azure. Real connections are
    // untouched — the router dispatches purely on the sentinel endpoint.
    let live: SharedCosmosApi = Arc::new(LiveCosmosApi::new(clients.clone()));
    let cosmos_api: SharedCosmosApi = Arc::new(sample_api::RoutingCosmosApi::new(live));

    tauri::Builder::default()
        .plugin(tauri_plugin_store::Builder::default().build())
        .plugin(tauri_plugin_dialog::init())
        // No fs plugin: every file this app touches is opened in Rust, on a path the user picked in a
        // dialog. Registering it would only expose file commands to the webview, which renders
        // documents that come out of someone else's database.
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_process::init())
        .setup(move |app| {
            use tauri::Manager;
            cosmos_api::manage_cosmos_state(app, clients, cosmos_api);
            let ai_provider: ai_query::SharedAiProvider = Arc::new(ai_query::LiveAiProvider);
            app.manage(ai_provider);
            if let Some(main) = app.get_webview_window("main") {
                window::configure(&main);
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::list_connections,
            commands::list_cosmos_accounts_via_azure_cli,
            commands::save_connection,
            commands::save_connection_via_azure_cli,
            commands::add_sample_connection,
            commands::delete_connection,
            commands::test_connection,
            commands::list_databases,
            commands::list_containers,
            commands::review_database_configuration,
            commands::get_usage_metrics,
            commands::analyze_cluster_load,
            commands::get_account_dashboard,
            commands::create_database,
            commands::create_container,
            commands::delete_database_resource,
            commands::delete_container_resource,
            commands::execute_query,
            commands::list_saved_queries,
            commands::save_saved_query,
            commands::delete_saved_query,
            commands::get_decrypted_document_preview,
            commands::save_document,
            commands::update_document,
            commands::delete_document,
            commands::export_container_to_file,
            commands::import_from_file,
            commands::cancel_container_job,
            commands::get_container_settings,
            commands::update_container_settings,
            commands::get_container_indexing_policy,
            commands::apply_container_indexing_policy,
            commands::recreate_container,
            commands::duplicate_container,
            commands::get_ai_settings,
            commands::save_ai_settings,
            commands::delete_ai_settings,
            commands::generate_ai_query,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
