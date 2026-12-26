# Architecture

This document describes the Cosmonaut architecture, data flow, and design choices from an engineering perspective.

## High-Level Overview
Cosmonaut is a Tauri desktop application with a React frontend. The core principle is a strict boundary between UI and secrets: Cosmos DB keys are stored and used only on the Rust side, while the UI only sees safe connection metadata.

At runtime:
- The React frontend renders the UI and collects user input.
- Frontend calls typed Tauri commands (IPC) for all Cosmos and persistence operations.
- The Rust backend handles connection management, SDK calls, REST fallbacks, and persistence via the Tauri store plugin.

## System Diagram
```mermaid
flowchart LR
  UI[React UI] -->|invoke| CMD[Tauri Commands]
  CMD --> STORE[Tauri Store]
  CMD --> API[CosmosApi seam]
  API --> CACHE[Cosmos Client Cache]
  CACHE --> SDK[azure_data_cosmos SDK]
  API --> REST[Cosmos REST API]
  REST --> AUTH[Key HMAC or Entra ID token]
  CMD --> MON[Azure Monitor]
  CMD --> AZCLI[az CLI]
  CMD --> AE[Always Encrypted decrypt]
  AUTH --> AZCLI
  AE --> KV[Azure Key Vault]
  STORE --> FS[(App Data JSON)]
```

`CosmosApi` fronts every data-plane operation. In production it is
`LiveCosmosApi`; tests swap in an in-memory fake, which is what makes the command
bodies testable without a live Cosmos account.

## Frontend Architecture
### State Stores
- `connectionStore`: connection list, active connection, open manager.
- `explorerStore`: databases + containers tree, selection state, refresh.
- `queryStore`: query tabs, execution state, saved queries list, history/favorites, document editing.

State is colocated with async operations so components remain thin.

### UI Structure
- `AppLayout`: unified toolbar frame (connection switcher left, actions right) + resizable panels.
- `AppearanceMenu`: Light / Dark / System appearance control; `system` is the default.
- `Sidebar`: connection explorer + saved query list, rendered on the macOS vibrancy surface.
- `StatusBar`: brand orb, version, and per-run result stats.
- `MainPanel`: editor and results.
- `QueryToolbar`: execution controls, RU estimate, templates, history/favorites, save actions, partition key input.

### Query Editor
- Monaco editor is used for SQL and JSON with theme sync (`vs` / `vs-dark`).
- `Ctrl/Cmd+Enter` runs the current query.
- Empty query execution is blocked in both toolbar and editor shortcut paths.

### Saved Queries UX
- Save with a name and scope (collection or connection).
- Sidebar shows saved queries grouped by scope.
- Clicking a saved query applies it to the active tab or opens a new tab for the collection.

### Smart Querying UX
- Query templates and quick builders (`Find by id`, `Latest N`, `Group by partition key`).
- Query history with per-connection filtering.
- Favorites across saved queries and history entries.
- Pre-run RU estimate based on query shape and execution settings.

### Explain View
- Results panel includes an explain tab with inferred query-plan pipeline stages.
- Explain combines query shape + runtime metrics (RU, latency, RU/s) for quick diagnostics.

### Theme and platform
- `next-themes` manages the theme class on `<html>`, defaulting to `system`.
- Monaco editor theme maps to app theme (`vs` / `vs-dark`).
- `src/lib/platform.ts` sets a `data-platform` attribute on `<html>` once at boot
  and `src/styles/tokens.css` branches off it. That attribute and
  `src-tauri/src/window.rs` are the only two places platform divergence lives.
- `cosmic-*` brand classes are confined to data surfaces (charts, RU badges,
  query stats, status dots, brand orb) and forbidden in chrome. A vitest check,
  `src/lib/brandBoundary.test.ts`, enforces the allowlist so it does not erode.

## Backend Architecture
### Commands (IPC)
Key Tauri commands (authoritative list lives in `generate_handler![]` in `src-tauri/src/lib.rs`):
- Connections: `list_connections`, `save_connection`, `delete_connection`, `test_connection`, `list_cosmos_accounts_via_azure_cli`, `save_connection_via_azure_cli`
- Resources: `list_databases`, `list_containers`, `create_database`, `create_container`, `delete_database_resource`, `delete_container_resource`
- Query: `execute_query`
- Saved queries: `list_saved_queries`, `save_saved_query`, `delete_saved_query`
- Documents: `get_document`, `save_document`, `update_document`, `delete_document`, `get_decrypted_document_preview`
- Container ops: `export_container`, `export_container_to_file`, `import_documents`, `import_from_file`, `recreate_container`, `duplicate_container`
- Container config: `get_container_settings`, `get_container_indexing_policy`, `apply_container_indexing_policy`
- Diagnostics: `review_database_configuration`, `get_usage_metrics`
- AI Query: `get_ai_settings`, `save_ai_settings`, `delete_ai_settings`, `generate_ai_query`

### Cosmos Access
- All data-plane work goes through the `CosmosApi` trait, resolved from Tauri managed state.
- `CosmosClientCache` maintains cached SDK clients per connection id.
- Listing databases/containers uses REST calls to avoid known SDK limitations.
- Queries and document operations use the SDK for paging, upserts, and deletes.
- Recreate flow uses REST + SDK and preserves container settings during re-creation.

### Authentication
A connection carries an `auth_mode`:
- **Key** — the account master key, signed per request with HMAC-SHA256. The default, so profiles stored before Entra ID support load unchanged.
- **Entra ID** — no key is stored. Requests are signed `type=aad&ver=1.0&sig=<oauth token>`; the OAuth token *is* the signature, not a `Bearer` header. Tokens come from the Azure CLI's cached login through a shared credential that caches until shortly before expiry, so a request does not spawn `az` per call.

Entra ID mode is what makes accounts with local auth disabled usable at all. It
needs a **data-plane** role assignment — control-plane roles such as Owner do not
grant data access, and a bare 403 is rewritten to say so.

### Persistence Model
Using `tauri-plugin-store`:
- `connections.json` holds `ConnectionProfile` (including the key, under key auth) and is never exposed to the frontend.
- `saved_queries.json` holds `SavedQuery` entries scoped to a connection or collection.

### Security Boundary
- UI only receives `ConnectionInfo` (no key).
- Keys are persisted and used only in Rust commands.
- `ConnectionProfile::credential` is the only sanctioned reader of the stored key; under Entra ID it returns no key, so a leftover key from a previous mode cannot be signed with.

## Data Flow Details
### Execute Query
1. UI sends `QueryRequest` with connection id, db, container, SQL, partition key.
2. Rust resolves the connection profile from the store.
3. `CosmosApi` returns a lazy page stream; `execute_query` consumes pages, accumulating RU charge and stopping at `max_items` without draining the rest.
4. Results are returned as JSON documents + count.

### AI Query
1. UI sends `AiQueryRequest` with connection id, db, container, the user's request and the editor's current query.
2. Rust loads the AI settings (`ai_settings.json`) and the connection profile.
3. It reads the container (partition key, indexing policy) and samples `SELECT TOP 20 * FROM c`. Only field paths and value types go into the prompt; values stay local. Either read failing degrades to a note instead of an error.
4. The `AiProvider` seam sends the chat request. `LiveAiProvider` dispatches on the configured provider; Azure OpenAI is the first, called over Chat Completions (`/openai/deployments/<name>/chat/completions?api-version=…`) or the Responses API (`/openai/v1/responses`, deployment in `model`, `store: false`), in JSON mode, with an `api-key` header or an Entra ID token from the Azure CLI (`https://cognitiveservices.azure.com`).
5. The answer must be one `SELECT` that `query_shape::classify` accepts across partitions, unless it is limited to one partition key value. Otherwise the model gets one correction turn.
6. `ai_query::review` checks the query against the indexing policy and returns notes (partition scope, unindexed filters/sorts, missing composite index, index-defeating functions).

Like connection keys, the Azure OpenAI key stays in Rust; the UI only sees `has_api_key`.

### Recreate Container (Restore Data)
1. Read current container settings (`partitionKey`, TTL, indexing policy, unique key policy, throughput when available).
2. Export documents to a temporary file via streaming writer.
3. Delete container.
4. Recreate container with preserved settings.
5. Import from the temporary file, emitting progress events.
6. Remove temporary file.

### Save Query
1. UI sends `SavedQueryRequest` with scope and SQL.
2. Rust validates scope (connection vs collection).
3. Query is saved to `saved_queries.json`.
4. UI updates local saved-query list.

### Apply Saved Query
- If collection-scoped, UI opens or focuses a tab for that container.
- If connection-scoped, UI applies to the active tab (requires a container context).

## Error Handling
- Rust returns structured `AppError` mapped to strings for the UI.
- UI reports failures via toast notifications with minimal blocking.

## Performance Considerations
- SDK clients are cached per connection id to avoid re-auth cost.
- Query results are limited by `max_items` to prevent rendering large sets.
- Recreate/import uses file-based streaming to avoid large in-memory payloads.
- Import/recreate emits progress events for long-running operations.
- Hierarchical partition key containers are handled during import by constructing multi-component partition keys.

## Extensibility Notes
- Saved queries can be enhanced with tags or folders in the same store.
- Query history is already persisted locally and can be expanded with richer metadata.
- Per-connection settings (default max items, editor preferences) can be stored alongside the connection profile.
- Explain panel can be upgraded to use native Cosmos diagnostics/index metrics once exposed by the backend.

## Files of Interest
- Frontend commands: `src/lib/commands.ts`
- Design tokens: `src/styles/tokens.css`
- Data-plane seam: `src-tauri/src/cosmos_api.rs`
- Entra ID credential: `src-tauri/src/auth.rs`
- Query state: `src/stores/queryStore.ts`
- Explorer state: `src/stores/explorerStore.ts`
- Backend commands: `src-tauri/src/commands.rs`
- Store logic: `src-tauri/src/store.rs`
- Models: `src-tauri/src/models.rs`
- AI Query: `src-tauri/src/ai_query/`, `src/components/editor/AiQueryPopover.tsx`
