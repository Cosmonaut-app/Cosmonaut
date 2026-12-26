# Cosmonaut — Rust Backend Architecture

Reference for the Rust side of Cosmonaut, a Tauri v2 desktop Cosmos DB explorer.
One section per module: what it is, why it exists, and what it exposes.

The backend has one job: be the only place that holds Cosmos DB account keys and
Azure credentials. The React frontend never sees a key — it holds opaque
connection IDs and asks the backend to act on its behalf. Every design decision
below follows from that.

## Layer map

```
                    ┌──────────────────────────────┐
   React frontend ─▶│ commands.rs  (Tauri IPC)     │  the only pub surface
                    └──────┬───────────────────────┘
                           │
        ┌──────────────┬───┴────────────┬─────────────────┬──────────────┐
        ▼              ▼                ▼                 ▼              ▼
    store.rs     cosmos_api.rs    azure_monitor.rs   azure_cli.rs  always_encrypted.rs
   (profiles)  (data-plane seam)   (Monitor REST)     (az shell)   (field decryption)
        │              │                │                 │              │
        │      ┌───────┴───────┐        │            ┌────┴────┐         │
        │      ▼               ▼        │            ▼         ▼         │
        │  rest_api.rs     cosmos.rs    │         auth.rs   (tokens)     │
        │ (direct REST)   (SDK cache)   │      (Entra ID credential)     │
        │      │               │        │            │                   │
        └──────┴───────────────┴────────┴────────────┴───────────────────┘
                                           ▼
                                models.rs  +  error.rs
                            (shared shapes, one error type)
```

Dependencies point downward only. `commands.rs` may call anything; nothing calls
`commands.rs` back.

`window.rs` sits outside this graph — it is called once from `lib.rs` at startup
and touches no Cosmos code.

## Modules

### `main.rs` — 6 lines

The desktop binary entry point. Delegates immediately to `cosmonaut_lib::run()`.

Exists as a separate thin file because the crate is built three ways
(`lib`, `cdylib`, `staticlib`, see `Cargo.toml`) so mobile and desktop targets can
share one `run()`. Keeping it empty means there is never target-specific logic
that only the desktop build exercises.

### `lib.rs` — ~81 lines of wiring

Declares the module tree, builds the Tauri application, registers plugins
(`opener`, `store`, `dialog`, `fs`), installs both the shared `CosmosClientCache`
and the `SharedCosmosApi` as managed state, calls `window::configure` on the main
window in the setup hook, and lists every IPC command in `generate_handler![]`.

**Why the `SharedCosmosApi` is managed state:** commands resolve their data plane
from Tauri state rather than constructing it, which is what lets tests inject
`FakeCosmosApi` and run the real command bodies under `MockRuntime`.

**Why it matters:** this file is the authoritative list of what the frontend can
invoke. A `#[tauri::command]` that is not in `generate_handler![]` is dead code
that compiles fine and fails at runtime — so adding a command means editing here.

### `commands.rs` — ~6,140 lines including its test module

Every `#[tauri::command]`: the complete IPC surface. Connections, database and
container CRUD, query execution, document CRUD, import/export, indexing policy,
container recreate/duplicate, and Azure Monitor usage metrics.

Each command follows the same shape:

1. Validate input, returning `AppError::InvalidInput` before any network call.
2. Load the `ConnectionProfile` (with credential) from `store`.
3. Do the work through the managed `CosmosApi`, or via `azure_cli` /
   `azure_monitor` for the control plane.
4. Return a key-free response type from `models`.

Commands are generic over `tauri::Runtime` so the same bodies run under
`MockRuntime` in tests.

**Why it exists as one module:** it is the trust boundary. Credentials enter at
step 2 and must not leave; keeping every command in one file makes it reviewable
in a single pass that nothing returns a `ConnectionProfile`.

**Why it is large:** it is ~30 commands, each mostly linear. The shared logic has
been pulled out into small private helpers that are unit-tested directly:
`validate_document_id`, `extract_partition_key_components`, `usage_timespan`,
`usage_filter`, `flatten_usage_metrics`, `sanitize_decryption_profile`,
`apply_query_metrics_header`, and the `ProgressTarget` progress emitters.

Notable behaviors worth knowing before editing:

- **`save_document` vs `update_document`.** `save_document` upserts;
  `update_document` uses `replace_item` so a document deleted by another client
  produces a 404 instead of being silently recreated.
- **Encrypted containers are read-only.** `reject_encrypted_container_writes`
  blocks writes to containers with a client encryption policy, because the Rust
  backend can decrypt for preview but cannot re-encrypt correctly.
- **`recreate_container` and `duplicate_container` stage through a temp file**
  rather than memory, and clean it up on both the success and error path.
- **`execute_query` clamps `max_items`** to `MAX_ITEMS_LIMIT` (10,000) to bound
  memory; a non-positive value is rejected outright. It consumes a lazy
  `QueryPageStream`, so stopping at `max_items` does not pay to drain the rest.
- **A bare 403 under Entra ID is rewritten** into an explanation that a
  data-plane role assignment is missing — control-plane roles such as Owner do
  not grant data access — naming the command that fixes it.

### `models.rs` — ~1,500 lines including tests

Every serde type crossing the IPC boundary, plus the Cosmos JSON shapes parsed
out of REST responses.

**The single most important thing in this module** is the
`ConnectionProfile` / `ConnectionInfo` split:

- `ConnectionProfile` — internal, **may contain the account key**. Never returned
  from a command.
- `ConnectionInfo` — what the frontend receives. Structurally cannot hold a key.

`impl From<&ConnectionProfile> for ConnectionInfo` is the one-way door between
them, and `test_connection_info_no_key_leak` pins that guarantee.

**`AuthMode` and `CosmosCredential`.** A profile authenticates either by account
key (`AuthMode::Key`, the serde default so pre-existing profiles deserialize
unchanged) or by Microsoft Entra ID RBAC (`AuthMode::EntraId`, no key stored).
`ConnectionProfile::credential` is the only sanctioned reader of `key` — it
returns `CosmosCredential::EntraId` under Entra mode, so a leftover key from a
previous mode can never be signed with.

Also defines `ThroughputConfig` (manual vs autoscale, serde-tagged),
`QueryStats`, the request/response types for each command, and
`ClientEncryptionPolicy::from_container_json`, which detects whether a container
uses Always Encrypted.

### `error.rs` — ~223 lines including tests

`AppError`, the single error type every fallible path returns, with variants for
`Connection`, `Cosmos`, `Store`, `NotFound`, `Serialization`, and `InvalidInput`.

**Why a hand-written `Serialize`:** Tauri requires command errors to serialize.
`AppError` serializes to its `Display` string, so the frontend receives a plain
readable message rather than a tagged enum it would have to destructure.

`From` conversions for `azure_core::Error` and `serde_json::Error` let call sites
use `?` instead of manual mapping.

### `store.rs` — ~289 lines including tests

Persistence for connection profiles and saved queries, on top of
`tauri-plugin-store` (JSON in the OS app-data directory): `connections.json` and
`saved_queries.json`.

**Why it is separate from `commands.rs`:** it is the only module that touches
disk, and it is generic over `Runtime`, which is what lets the tests run against
Tauri's `MockRuntime` and exercise real save/load/delete round trips without a
window.

**Deliberate behavior:** `get_profiles_from_store` returns an empty vec when the
stored JSON is malformed rather than erroring. A corrupted store degrades to
"no saved connections" instead of bricking startup.

### `cosmos.rs` — ~192 lines including tests

`CosmosClientCache`: a `RwLock<HashMap<String, CosmosClient>>` mapping connection
ID to SDK client, installed as Tauri managed state.

**Why it exists:** `CosmosClient` construction performs network setup and is
expensive; without a cache every document read would rebuild one. Clients are
internally thread-safe and cheap to clone, so sharing is correct.

Uses double-checked locking in `get_or_create`: a read-lock fast path, then a
re-check after acquiring the write lock so two concurrent callers cannot both
insert. `evict` must be called whenever credentials change or a connection is
deleted — `save_connection` and `delete_connection` both do.

### `rest_api.rs` — ~1,253 lines including tests

Direct, hand-signed Cosmos DB REST calls.

**Why it exists at all, given there is an official SDK:** the SDK's
`query_containers` sends a POST that Cosmos DB interprets as a *create container*
request. Listing containers via the SDK is therefore unsafe. Once REST was needed
for listing, the operations the SDK does not expose — throughput offers, indexing
policy replacement, client encryption key documents — landed here too.

Structure: all endpoint functions are built on four shared primitives, so
authentication, headers, and error mapping exist in exactly one place each.

| Helper | Role |
| --- | --- |
| `generate_auth_token` | HMAC-SHA256 master key signature per the Cosmos DB access-control spec |
| `generate_aad_auth_token` | Entra ID form — `type=aad&ver=1.0&sig=<oauth token>`. The OAuth token *is* the signature; it is not a `Bearer` header |
| `authorized_request` | Builds a signed request with `Authorization`, `x-ms-date`, `x-ms-version` |
| `send` / `ensure_success` | Transport errors → `Connection`; non-2xx → `Cosmos` with status and body |
| `json_body` | Parses a success body, mapping failures to `Serialization` |

`ContainerDefinition` bundles the six settings that define a container so
`create_container`, `recreate_container`, and `duplicate_container` all replay the
same shape — if a new Cosmos setting must be preserved across a recreate, adding
it to this struct surfaces every site that needs updating.

`get_resource_throughput_rest` intentionally returns `Ok(None)` rather than an
error on a non-2xx: serverless accounts have no throughput offer, and that is a
normal state, not a failure.

`urlencoding` is hand-rolled because the auth token must be percent-encoded with
exactly the unreserved set Cosmos DB expects; a general-purpose encoder with
different escaping rules produces signatures the service rejects.

### `azure_cli.rs` — ~167 lines including tests

Wrapper around shelling out to the `az` CLI.

**Why shell out instead of using an Azure SDK credential:** Cosmonaut
deliberately stores no Azure AD credentials of its own. It borrows the session
the user has already established with `az login`, so there is nothing extra to
leak, expire, or revoke.

Four call sites need this — management tokens, Key Vault tokens, Cosmos account
keys, account listing — and all four need the same handling: run the command, map
a missing binary to a clear "install `az`" message, turn a non-zero exit into a
useful error, and detect the signed-out case to append "Run 'az login' first."
`run`, `run_with`, `run_non_empty`, and `run_non_empty_with` provide that once.

`run_non_empty` exists because for tokens and keys, empty stdout with a zero exit
code is a failure — returning an empty string would surface much later as a
confusing auth error.

### `auth.rs` — ~517 lines including tests

Microsoft Entra ID token acquisition for the Cosmos DB data plane.

`AzureCliCredential` implements `azure_core::TokenCredential` on top of
`az account get-access-token`, so RBAC connections borrow the same `az login`
session everything else in the app uses. Tokens are cached until five minutes
before expiry (`EXPIRY_SKEW_SECONDS`) — without that, every request would spawn
an `az` process.

**Security-relevant detail:** the credential rejects any scope that is not the
Cosmos DB data-plane audience rather than returning a token for the wrong
audience. The token fetcher is injectable, which is how the cache and expiry
logic are tested without a real login.

**Known follow-up:** a native `azure_identity` credential chain would remove the
`az` dependency. Not required for RBAC connections to work.

### `cosmos_api.rs` — ~624 lines · `fake_cosmos_api.rs` — ~663 lines (test-only)

`CosmosApi` is the trait every data-plane operation goes through.
`LiveCosmosApi` forwards to `rest_api` and the SDK; `FakeCosmosApi` is an
in-memory stand-in registered only under `#[cfg(test)]`.

**Why the seam exists:** before it, command bodies could only be exercised
against a live Cosmos account, so they were untested. Commands now resolve the
API from Tauri managed state, which a test can populate with the fake.

**Design rule:** methods return raw data, not finished command results. Query
execution returns a lazy `QueryPageStream` of `QueryPage` values so pagination
limits, request-charge accumulation, progress reporting, and validation all stay
in `commands.rs` where they are testable.

### `azure_monitor.rs` — ~102 lines including tests

Azure Monitor metrics retrieval for the usage dashboard, split out of
`commands.rs` so the HTTP call is isolated and the request-shaping and
response-flattening logic around it can be tested without a network.

`fetch_metrics` passes `query_params` through verbatim: the caller owns metric
selection, timespan, and filter, and this module only performs the request.
Authenticates against the management-plane audience via `azure_cli`.

### `metric_catalog.rs` — ~280 lines including tests

What Azure Monitor publishes for an account: which metrics exist, and which
aggregations each supports. Every metrics request is built from it.

**Why it exists:** asking for an aggregation a metric does not have is not a
partial result. `TotalRequests` has no maximum, and requesting one answers

```text
501 InvalidSamplingType: Sampling type is not found. SamplingType:Max.
```

for the whole request — which is how the request charts came to read zero next
to storage charts that worked. Naming a metric the account does not publish
(`TotalRequestsPreview`, on most accounts) fails the same way.

The catalog also reads the per-metric `errorMessage` Azure returns inside an
otherwise successful response, so a metric that could not be sampled is
reported rather than charted as a flat zero.

**Design rule:** an empty catalog — the definitions call failed on its own —
means every caller falls back to what it asked for before. Filtering every
metric away there would turn a degraded read into an empty one.

### `dashboard.rs` — ~600 lines including tests

The account-wide metric panels: requests by status code, throttles by
collection, normalized RU by collection, data and index storage, server-side
latency, service availability. Panels are a static table, because the value of
the view is that it asks the same questions of every account.

`commands::get_account_dashboard` issues one Azure Monitor request per panel.
They want different aggregations, different dimension splits, and — for service
availability, which is published hourly — a different interval, and Azure
Monitor rejects a request whose split does not apply to every metric named in
it. Per-panel requests also mean an account that does not publish one metric
loses that panel rather than the dashboard, which is what `degraded` records.

**Design rule:** points that share a bucket combine according to the panel's
aggregation. Two regions reporting 60% normalized consumption is 60%, not 120%;
two regions reporting 10 requests is 20.

### `load_advisor.rs` — ~1,000 lines including tests

Turns a scope's Azure Monitor series into ranked findings: throttle rate,
partition saturation and skew, provisioned-versus-consumed headroom, autoscale
versus manual, index storage overhead, write-heavy wildcard indexing, and RU
growth across the window.

Every function is pure over already-fetched metrics, so each threshold is
exercised without a subscription; `commands::analyze_cluster_load` owns the
fetching and the dimension splits the readings depend on.

**Design rule:** a metric that could not be read is reported in `degraded`
rather than defaulted. A missing status-code split makes `throttle_rate` `None`,
not `0` — the two lead to opposite decisions. Findings carry a `LoadAction`
naming the screen that resolves them; the advisor never changes anything itself.

### `window.rs` — ~25 lines

Native window materials. On macOS, applies the `Sidebar` vibrancy material (what
Finder and Mail use for their source lists) to the main window; a no-op `cfg`
stub on every other target.

Vibrancy failure is logged, not panicked on — the window still works, it is just
opaque. This is the only platform branch in the Rust codebase; the frontend
mirrors it via the `data-platform` attribute.

### `always_encrypted.rs` — ~1,021 lines including tests

Client-side decryption for Cosmos DB Always Encrypted fields, so encrypted
documents can be *previewed* in plaintext.

Implements the `AEAD_AES_256_CBC_HMAC_SHA256` scheme end to end:

1. Read the container's client encryption policy to find encrypted paths.
2. Fetch each referenced client encryption key document via `rest_api`.
3. Unwrap the data encryption key through Azure Key Vault (token from
   `azure_cli`).
4. Derive separate encryption and MAC subkeys via HMAC over UTF-16LE salts —
   matching the SQL Server cell-encryption derivation Cosmos DB reuses.
5. Verify the authentication tag, then AES-256-CBC decrypt and decode the leading
   type marker back into the correct JSON type.

**Why decrypt-only:** re-encrypting correctly requires key rotation and policy
handling this module does not implement, so `commands.rs` blocks writes to
encrypted containers rather than risk writing corrupt ciphertext.

**Security-relevant details:** the auth tag is verified *before* decryption, so a
tampered payload is rejected rather than decrypted; a mismatch between the
configured Key Vault key and the document's key is reported explicitly instead of
silently returning ciphertext; and `/id` fields use base64url, which
`decrypt_scalar_value` handles via its `is_id` flag.

This is the most security-sensitive module in the codebase and carries the
heaviest unit test coverage per line: wrong-length keys, malformed payloads,
unknown ciphertext versions, tampered auth tags, invalid UTF-8, and every type
marker.

### `tests.rs` — 1,095 lines

Cross-cutting tests over the model layer: query statistics accumulation,
RU/s arithmetic, export/import payload shapes, saved-query scoping, and
request-deserialization compatibility.

**Note on naming:** the module is called `integration_tests`, but these are
data-model tests, not integration tests — they construct and assert on types
rather than exercising a running system. Genuine integration testing would need a
live Cosmos account or the emulator; see "Known gaps" below.

### `build.rs`

Runs `tauri_build::build()` to generate the Tauri context, embed frontend assets,
and apply the capability configuration from `capabilities/`.

## Testing

```bash
cargo test    --manifest-path src-tauri/Cargo.toml    # 414 tests
cargo clippy  --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```

Tests live in `#[cfg(test)] mod tests` next to the code they cover, which lets
them reach private helpers directly — the reason coverage sits on small pure
functions rather than only on public commands.

| Module | Focus |
| --- | --- |
| `always_encrypted` | Crypto round trips, tamper rejection, malformed payloads |
| `rest_api` | Auth signing, request building, response parsing |
| `commands` | Command bodies against `FakeCosmosApi` + `MockRuntime`, input validation, partition keys, query metrics, usage metrics |
| `models` | Serde contracts, key-leak prevention, auth-mode defaulting |
| `store` | CRUD round trips against `MockRuntime`, corrupt-store tolerance |
| `error` | Display and serialization for all variants |
| `auth` | Token caching, expiry skew, wrong-audience rejection |
| `azure_cli` | Failure-message construction, login-hint detection |
| `cosmos` | Cache lifecycle, eviction, invalid endpoints |

Each `MockRuntime` test app gets its own identifier so parallel tests do not
share one store file and observe each other's writes.

### Known gaps

These are deliberate, not oversights — each needs infrastructure the unit suite
does not have:

- **No HTTP-level tests for `rest_api` endpoint functions.** Signing and parsing
  are tested; the wire round trip is not. A `wiremock` dev-dependency would let
  the request/response path be tested without a live account.
- **No end-to-end tests against the Cosmos DB emulator.** The natural home for
  verifying import/export, recreate, and duplicate against a real service.
