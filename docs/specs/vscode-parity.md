# VS Code Extension Parity — Specs 1–5

> **Status: specification — not implemented** as of 2026-07-19. Code blocks below
> are proposed shapes, not descriptions of existing modules.

Five features Cosmonaut lacks versus the Azure Cosmos DB VS Code extension.
Ordered by dependency: spec 2 is the largest refactor and specs 1, 4, 5 are
independent of it.

---

## 1. Local emulator support

### Problem

`ConnectionProfile` assumes a real Azure account. Two things break against the
emulator:

- The emulator serves a self-signed certificate. `rest_api::HTTP_CLIENT`
  (`src-tauri/src/rest_api.rs:21`) and the SDK client
  (`src-tauri/src/cosmos.rs:60`) both reject it.
- `CosmosClient::builder().build(account, RoutingStrategy::ProximityTo(Region::EAST_US))`
  pins a region. The emulator has none.

### Design

Add a flag to the profile rather than sniffing the endpoint. Endpoint sniffing
(`localhost`, `127.0.0.1`) breaks for emulators on a LAN host or in a container
with a hostname, and it silently downgrades TLS verification — a flag makes the
downgrade explicit and user-chosen.

```rust
// models.rs — ConnectionProfile and ConnectionInfo
#[serde(default)]
pub is_emulator: bool,
```

`#[serde(default)]` keeps stored profiles readable without a migration.

### Backend changes

**`rest_api.rs`** — the single shared `HTTP_CLIENT` can no longer serve both
cases. Replace the `Lazy<Client>` with two:

```rust
static HTTP_CLIENT: Lazy<Client> = /* unchanged */;
static EMULATOR_HTTP_CLIENT: Lazy<Client> = Lazy::new(|| {
    Client::builder()
        .timeout(Duration::from_secs(30))
        .danger_accept_invalid_certs(true)
        .build()
        .expect("Failed to create emulator HTTP client")
});

fn http_client(is_emulator: bool) -> &'static Client { ... }
```

Every `rest_api` fn currently takes `(endpoint, key)`. That pair is now a
triple and is already threaded through ~15 call sites in `commands.rs`. Rather
than add a third positional `bool` (easy to pass wrong at a call site, and
`bool` params read badly), introduce a borrowed context struct:

```rust
pub struct CosmosCtx<'a> {
    pub endpoint: &'a str,
    pub key: &'a str,
    pub is_emulator: bool,
}

impl<'a> From<&'a ConnectionProfile> for CosmosCtx<'a> { ... }
```

Change `rest_api` signatures from `(endpoint: &str, key: &str, ...)` to
`(ctx: &CosmosCtx<'_>, ...)`. Call sites in `commands.rs` become
`rest_api::get_container_rest(&(&profile).into(), &db, &container)`. This is
mechanical but touches every REST fn — do it as its own commit before the
emulator logic lands, so the emulator diff stays small.

**`cosmos.rs`** — the SDK path. Check whether the pinned `azure_data_cosmos`
version exposes a transport/TLS override on `CosmosClient::builder()`. If it
does, use it plus a region-less routing strategy for emulator profiles. If it
does not, the emulator cannot use the SDK, and query execution (which goes
through the SDK, not `rest_api`) will fail against it.

**Verify this before committing to the spec** — it decides whether emulator
support is "small" or "port query execution to REST too". If the SDK can't be
configured, scope option B is: add a REST-based query path in `rest_api.rs`
(`POST dbs/{db}/colls/{c}/docs` with `x-ms-documentdb-isquery: true` and
`Content-Type: application/query+json`), used for emulator profiles only.

### Frontend changes

- `ConnectionForm.tsx`: an "Azure Cosmos DB Emulator" checkbox. When checked,
  prefill endpoint `https://localhost:8081` and the emulator's well-known key
  (`C2y6yDjf5/R+ob0N8A7Cgv30VRDJIWEHLM+4QDU5DE2nQ9nDuVTqobD4b8mGGyPMbIZnqyMsEcaGQy67XIw/Jw==`),
  both editable. Show an inline warning that TLS verification is disabled.
- `ConnectionList.tsx` / `Sidebar.tsx`: an "Emulator" badge on the node.
- `list_cosmos_accounts_via_azure_cli` is irrelevant for emulator profiles —
  no change needed, it's a separate entry path.

### Tests

- `models.rs`: a stored profile JSON without `is_emulator` deserializes with
  `false`.
- `rest_api.rs`: `http_client(true)` and `http_client(false)` return different
  clients.
- `ConnectionForm.test.tsx`: checking the emulator box prefills endpoint and
  key; unchecking clears them.
- Manual: run the emulator, connect, list databases, run a query, insert a doc.

### Risk

`danger_accept_invalid_certs` is a real TLS downgrade. It must be reachable
only from `is_emulator: true` profiles — never a global setting, never a
fallback on cert error. Add a comment at the `EMULATOR_HTTP_CLIENT` definition
saying so.

---

## 2. Entra ID data-plane auth

### Problem

`ConnectionProfile.key: String` is the only credential the codebase knows.
It is consumed in two places:

- `rest_api::generate_auth_token` — base64-decodes the key and HMAC-signs
  every request.
- `cosmos.rs` — `AccountReference::with_authentication_key(endpoint, Secret)`.

Accounts with local auth disabled (`disableLocalAuth: true`, common in
enterprise policy) cannot be used at all. Note the existing az-CLI path
(`save_connection_via_azure_cli`) uses Azure only to *fetch the account key* —
it is not RBAC auth.

There is already a working bearer-token pattern to copy:
`always_encrypted.rs:224` (`get_key_vault_access_token_via_az_cli`) and
`commands.rs:792` (`.bearer_auth(token)`).

### Design

Make the credential an enum:

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case", tag = "kind")]
pub enum CosmosCredential {
    /// Account master key.
    Key { key: String },
    /// Microsoft Entra ID RBAC via the Azure CLI's cached login.
    EntraId,
}
```

Storage migration: existing profiles serialize `key` as a bare string field.
Deserialize with a custom `Option<String> + Option<CosmosCredential>` shim, or
simpler — keep `key: String` on disk and add
`#[serde(default)] auth_mode: AuthMode` where `AuthMode::Key` is the default
and `key` is ignored when `auth_mode == EntraId`. **Prefer the second**: no
migration, no custom Deserialize, and the on-disk shape stays diffable. The
cost is a nullable-ish `key` field, which the type system won't enforce — so
gate it behind an accessor:

```rust
impl ConnectionProfile {
    pub fn credential(&self) -> CosmosCredential { ... }
}
```

and stop reading `.key` directly anywhere outside that accessor.

### Token acquisition

Scope for the Cosmos data plane is `https://cosmos.azure.com/.default`.

```rust
// auth.rs (new)
pub async fn get_cosmos_access_token() -> Result<String, AppError> {
    // az account get-access-token --scope https://cosmos.azure.com/.default -o json
}
```

Mirror `always_encrypted.rs:224`'s shelling-out approach for consistency, but
add a token cache — every REST call would otherwise spawn a process. Cache in
a `RwLock<Option<CachedToken>>` keyed by nothing (single scope), storing
`expires_on` and refreshing 5 minutes early.

The az CLI dependency is already a project-wide assumption
(`list_cosmos_accounts_via_azure_cli`, Key Vault unwrap), so this adds no new
external requirement. A native `azure_identity::DefaultAzureCredential` would
be better long-term — flag it as follow-up, don't block this spec on it.

### Header construction

`generate_auth_token` returns the `Authorization` header value. For Entra ID
the value is `type=aad&ver=1.0&sig=<base64 token>`, URL-encoded — **not** a
plain `Bearer` header. Verify against the REST docs before implementing; this
is the single most likely thing to get wrong.

Change `authorized_request` (`rest_api.rs:91`) to build the header from
`CosmosCtx`'s credential rather than always calling `generate_auth_token`.
`CosmosCtx` from spec 1 becomes:

```rust
pub struct CosmosCtx<'a> {
    pub endpoint: &'a str,
    pub credential: CosmosCredential,
    pub is_emulator: bool,
}
```

Because token acquisition is async, `authorized_request` must become `async fn`.

### SDK path

`AccountReference::with_authentication_key` has a credential-based sibling in
`azure_data_cosmos` — confirm the exact constructor on the pinned version and
pass an `azure_identity` credential. If unavailable, Entra ID profiles are
REST-only and query execution needs the REST query path described in spec 1's
option B. **These two specs share that fallback** — if either forces it, build
it once.

### Frontend changes

- `ConnectionForm.tsx`: an auth-mode radio — "Account key" / "Microsoft Entra
  ID". Entra ID hides the key field entirely.
- `test_connection` should surface a clear error when the signed-in principal
  lacks a Cosmos data-plane role assignment (403). The message should name the
  built-in role (`Cosmos DB Built-in Data Contributor`) — a bare 403 sends
  users hunting through the portal.
- `ConnectionInfo` gains `auth_mode` so the sidebar can badge it.

### Tests

- Profile JSON without `auth_mode` deserializes as `Key`.
- `credential()` returns `EntraId` regardless of a stale `key` value when
  `auth_mode == EntraId`.
- Token cache returns the cached token inside the validity window and refetches
  after expiry (inject a clock).
- Manual: an account with `disableLocalAuth: true`.

### Risk

Highest-effort item here. The signature refactor in spec 1 is a prerequisite —
land spec 1 first even if emulator support itself is deferred.

---

## 3. Azure portal deep links

### Problem

No way to jump from a container to its portal blade for anything Cosmonaut
doesn't surface (backup config, firewall, keys rotation).

### Design

`CosmosAzureResource` (`models.rs:50`) already carries `id`, `account_name`,
`resource_group`, `subscription_id` — everything a deep link needs. It is
populated only via `save_connection_via_azure_cli`, so links are available for
CLI-discovered connections and absent for manually-entered ones. Hide the menu
item when `azure_resource` is `None` rather than showing a disabled one.

URL shapes:

```
Account:   https://portal.azure.com/#@/resource{id}/overview
Data Expl: https://portal.azure.com/#@/resource{id}/dataExplorer
Metrics:   https://portal.azure.com/#@/resource{id}/metrics
```

`{id}` is the full ARM resource ID, already stored. Database and container
deep links inside Data Explorer are not stable URLs — do not attempt them;
link to the account's Data Explorer and stop there.

### Implementation

Pure frontend. `@tauri-apps/plugin-opener` (or `shell.open`) — check which is
already in `Cargo.toml`/`package.json` before adding a dependency.

- `src/lib/portalLinks.ts`: `accountUrl(resource)`, `dataExplorerUrl(resource)`,
  `metricsUrl(resource)`. Pure functions, trivially testable.
- `Sidebar.tsx` connection context menu: "Open in Azure portal" submenu.
- `UsageMetricsDialog.tsx`: a "View in portal" link — it already deals with
  Monitor data, so this is the natural home for the metrics link.

### Tests

`portalLinks.test.ts` — URL shape for a known resource ID, including one with
characters needing encoding.

### Risk

Low. No backend change.

---

## 4. CSV import and export

### Problem

`ExportData` / `ExportMetadata` (`commands.rs:1804`) emit JSON only.
`export_container_to_file` streams via `BufWriter` — the streaming shape is
already right, only the serializer is fixed.

### Design

**Export.** Add a format to `ExportToFileRequest`:

```rust
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(rename_all = "snake_case")]
pub enum ExportFormat { Json, Csv }
```

CSV needs a column set, but Cosmos documents are schemaless. Two-pass over a
container is unacceptable for large exports, so: **derive columns from the
first N documents** (N = the existing default page size — reuse the named
constant from commit `b6fd5db`), write the header, then for each subsequent
document write known columns and drop unknown ones. Report the count of
dropped fields in `ExportToFileResult` so the UI can warn rather than silently
losing data.

Nested values (objects, arrays) serialize as compact JSON strings in their
cell. Flattening to dotted paths is tempting but produces unstable column sets
across documents — reject it.

Always include `id` and the partition key paths as leading columns, even if
absent from the sample.

Use the `csv` crate (writes RFC 4180 quoting correctly) rather than hand-rolling
escaping.

**Import.** `import_from_file` currently parses JSON. Detect format by
extension, with an explicit override in the dialog. CSV rows become flat JSON
objects; every value is a string unless it parses cleanly as a number, `true`,
`false`, or `null`. This coercion is lossy and surprising (a zip code `01234`
becomes `1234` if coerced as a number) — so **do not coerce numbers with
leading zeros**, and surface the coercion rules in the import dialog.

A CSV row missing the container's partition key path must fail that row with a
clear per-row diagnostic. `importDiagnostics.ts` already models per-row
outcomes — reuse it.

### Frontend changes

- `ContainerActionsDialog.tsx`: a format select on the export step.
- `ImportOutcome.tsx`: show the dropped-column / coercion warnings.

### Tests

- Column derivation from heterogeneous sample docs.
- A document with a field outside the derived columns increments the drop count.
- Nested object → compact JSON string in cell.
- Quoting: values containing `,`, `"`, and newlines round-trip.
- CSV → JSON coercion table, including the leading-zero case.
- Round-trip: export a container to CSV, import to an empty container, compare
  (with documented lossiness — nested values will come back as strings).

### Risk

The round-trip is **not** lossless for nested data. Say so in the export
dialog. Users who need fidelity should use JSON.

---

## 5. Query IntelliSense / auto-completion

### Problem

Monaco is wired up (`QueryEditor.tsx`, `monacoTheme.ts`) but no completion
provider is registered.

### Design

Three completion sources, in increasing cost:

1. **Keywords and built-in functions** — static list. `SELECT`, `FROM`,
   `WHERE`, `JOIN`, `VALUE`, `DISTINCT`, `ORDER BY`, `OFFSET`/`LIMIT`, plus
   Cosmos SQL functions (`ARRAY_CONTAINS`, `IS_DEFINED`, `STARTSWITH`,
   `ST_DISTANCE`, …). Zero network cost. Ship this alone if effort is tight —
   it delivers most of the perceived value.
2. **Container names** — already in the Zustand store from the explorer tree.
   Offer after `FROM`.
3. **Document field paths** — sampled from the current result set. When a
   query returns rows, walk the first ~50 documents and collect JSON paths to
   a depth limit of 3. Offer them after `c.` (or whatever alias the query
   declares).

Source 3 is the one that makes this feel like the VS Code extension, and it is
cheap because it piggybacks on results already in memory — no extra queries.
Its weakness is that it is empty until a query has run. Accept that; do not add
a speculative `SELECT TOP 50 * FROM c` on container expand, which costs RUs the
user didn't ask for.

### Implementation

- `src/lib/cosmosSqlCompletion.ts`
  - `COSMOS_KEYWORDS`, `COSMOS_FUNCTIONS` — static tables with signature
    documentation for the hover card.
  - `collectFieldPaths(docs: unknown[], maxDepth = 3): string[]` — pure.
  - `parseAlias(sql: string): string | null` — extracts the `FROM c` alias so
    field completions trigger on the right prefix. A regex is fine; a real
    parser is out of scope.
  - `createCompletionProvider(deps)` — takes container names and field paths
    via a getter so it reads live store state without re-registering.
- `QueryEditor.tsx`: register on mount via
  `monaco.languages.registerCompletionItemProvider('sql', …)`, dispose on
  unmount. Register once per Monaco instance, not per editor — with
  `QueryTabs.tsx` mounting multiple editors, per-editor registration produces
  duplicate suggestions.

### Tests

- `collectFieldPaths`: nested objects, arrays of objects, depth cap, dedupe
  across heterogeneous docs, no crash on `null`/primitives at root.
- `parseAlias`: `FROM c`, `FROM c AS x`, `FROM root r`, subqueries (return the
  outermost), malformed input returns `null`.
- Provider returns keyword items at statement start, container items after
  `FROM`, field items after `<alias>.`.

### Risk

Low, and entirely additive. Duplicate-registration is the one real bug risk —
cover it with the mount/unmount test.

---

## Sequencing

```
spec 1 signature refactor (CosmosCtx)
   ├── spec 1 emulator
   └── spec 2 Entra ID
spec 3 portal links     ─┐
spec 4 CSV              ─┼── independent, any order, any time
spec 5 completion       ─┘
```

Specs 3–5 touch no shared surface and can land in parallel with the spec 1/2
line.

## Open questions to resolve before implementing

1. Does the pinned `azure_data_cosmos` expose a TLS/transport override and a
   token-credential constructor? If neither, specs 1 and 2 both need the REST
   query path — build it once, as its own commit, first.
2. Is the Entra ID Cosmos header `type=aad&ver=1.0&sig=<token>` or a plain
   `Bearer`? Confirm against the REST access-control docs.
3. Is `@tauri-apps/plugin-opener` already a dependency, or does spec 3 add one?
