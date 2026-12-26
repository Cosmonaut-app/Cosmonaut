# Cosmonaut

Cosmonaut is a lightweight Cosmos DB explorer built with Tauri + React. It focuses on fast query iteration, minimal UI friction, and keeping connection secrets on the Rust side of the app.

It is free and open source under the [Apache License 2.0](LICENSE).

## Stand with Ukraine

The maintainers of Cosmonaut:

- unequivocally condemn Russia and its military aggression against Ukraine
- recognize that Russia is an occupant that unlawfully invaded a sovereign state
- hold that [Russia is a terrorist state](https://www.europarl.europa.eu/doceo/document/RC-9-2022-0482_EN.html)
- fully support Ukraine's territorial integrity, including its claims
  over [temporarily occupied territories](https://en.wikipedia.org/wiki/Russian-occupied_territories_of_Ukraine)
- reject false narratives perpetuated by Russian state propaganda

This is our position, not a condition of the license.

To learn more about the war and how you can help, [click here](https://war.ukraine.ua/). Glory to Ukraine! 🇺🇦

## Install

Installers are published on [GitHub Releases](https://github.com/Cosmonaut-app/Cosmonaut/releases):

- **macOS 11 or later:** `.dmg`, for Apple silicon or Intel
- **Windows (x64):** `-setup.exe`

The first release is not published yet. Until it is, [build from source](#getting-started). There are no
Linux installers.

Builds may be unsigned, in which case the operating system warns you or blocks the first launch. Only
bypass the warning for a file you downloaded from the releases page above.

- **macOS:** try to open the app, then allow it under System Settings → Privacy & Security. If macOS says
  the app is damaged, run `xattr -dr com.apple.quarantine /Applications/Cosmonaut.app`.
- **Windows:** in the SmartScreen dialog, choose "More info", then "Run anyway".

## Features

### Connection & Explorer

- Native desktop app via Tauri (Rust backend + React frontend).
- Multiple saved Cosmos DB connections.
- Two auth modes per connection:
  - Account key (stored on the Rust side, never returned to the frontend).
  - Microsoft Entra ID (RBAC) — no key stored; works with accounts that have local auth disabled. Requires `az login` and a **data-plane** role assignment.
- Azure CLI account discovery — list Cosmos accounts and save a connection without pasting a key.
- Explorer tree for connections, databases, and containers.
- Create and delete databases and containers.
- Container node tooltips with partition key and quick usage hints.
- Context menu actions for opening query tabs and container management.

### Query Workbench

- Monaco SQL editor with fast tab-based workflow.
- Run query results in multiple views:
  - Table
  - JSON
  - Document
  - Explain
- Cross-partition toggle and partition key targeting.
- Max-items control and basic RU estimate before execution.
- Empty-query guard prevents accidental backend execution.

### Smart Querying

- Query history.
- Query favorites.
- Reusable query templates.
- Quick helpers:
  - Find by id
  - Latest N documents
  - Group by partition key
- Saved queries with two scopes:
  - Connection-level
  - Collection-level

### AI Query

- Describe the data you want in plain language and get a Cosmos DB query back.
- Runs on your own Azure OpenAI deployment, signed with an API key or your `az login` (Entra ID),
  over Chat Completions or the Responses API (`/openai/v1/responses`, needed by some newer models).
- The model sees your request, the query in the editor, the container's partition key and indexing
  policy, and the field names and types of up to 20 sampled documents. The values in those documents
  are not sent. See [Network access and privacy](#network-access-and-privacy).
- Every answer is checked before you see it: it must be a single `SELECT` the app can run, and
  it is reviewed for RU cost (partition key filter, unindexed paths, missing composite indexes,
  functions that stop index use). An answer the app cannot run goes back to the model once for
  a rewrite.
- A query limited to one partition key value is applied with that value, so it runs as a
  single-partition query.

### Container Operations

- Export container data to file (streaming, large dataset friendly).
- Import from file (streaming).
- Recreate container while preserving settings (throughput, TTL, indexing policy, unique keys, partition key paths).
- Duplicate container (schema/settings clone), optionally with data copy.
- View and apply container indexing policy.
- Progress events for long-running container actions.
- Failure diagnostics for import/duplicate with per-document errors and likely-cause summaries.

### Diagnostics & Analysis

- Usage metrics dashboard backed by Azure Monitor (requires `az login`).
- Account dashboard — the panels the Azure portal puts on a Cosmos account's overview blade: requests by
  status code, throttles by collection, normalized RU by collection, data and index storage, server-side
  latency, service availability.
- Load advisor — reads the same metrics into ranked findings: throttling, partition saturation and skew,
  headroom against provisioned throughput, autoscale versus manual, index storage overhead, write-heavy
  wildcard indexing, and RU growth. Findings link to the screen that resolves them.
- Database configuration review (throughput, TTL, indexing findings).
- Index advisor — suggestions derived from executed queries, applyable to the container policy.
- Insights dashboard with CSV export.

### Always Encrypted

- Decrypt-only preview of Cosmos DB Always Encrypted fields (`AEAD_AES_256_CBC_HMAC_SHA256`).
- Key unwrapping via Azure Key Vault using the `az login` session.
- Writes to encrypted containers are blocked — the backend cannot re-encrypt.

### UI & UX

- Native macOS chrome: unified toolbar, vibrancy sidebar, system accent and typography.
- Light / Dark / System appearance, following the system setting by default.
- Sidebar + editor/results resizable layout, with a status bar for per-run stats and the app version.

## Network access and privacy

Cosmonaut has no telemetry, no analytics and no accounts, and the project runs no server. The app
connects to:

| Host | When | What for |
| --- | --- | --- |
| Your Cosmos DB endpoint, and the regional endpoints the account reports | You use a connection | Queries, documents, container management |
| `management.azure.com` | You open a metrics, dashboard or advisor view | Azure Monitor metrics for your account |
| Your Key Vault | You preview Always Encrypted fields | Unwrapping the data encryption key |
| Your Azure OpenAI endpoint | You use AI Query | Generating a query |
| `github.com`, and the GitHub hosts it redirects downloads to | Once at startup, and when you accept an update | Update check and download |

- **Azure CLI.** For Entra ID tokens, account discovery and key lookup the app runs your installed `az`,
  which makes its own connections to Azure and has its own
  [telemetry setting](https://learn.microsoft.com/cli/azure/azure-cli-configuration).
- **Azure SDK.** Microsoft's Cosmos DB SDK makes one request to `169.254.169.254`, the link-local Azure VM
  metadata address, to find out whether it is running on an Azure VM. The address is not reachable over
  the internet.
- **Update check.** The app requests `latest.json` from this repository's GitHub Releases. If the check
  fails, it fails silently and the app works as usual.
- **Windows installer.** It downloads the WebView2 runtime from Microsoft if the machine lacks it.

### What AI Query sends

AI Query is off until you configure an Azure OpenAI resource. Each request sends that resource:

- your request, and the text of the query in the editor (up to 4,000 characters), **including any values
  written in it**
- the database and container names, partition key paths and indexing policy
- the field names and value types of up to 20 sampled documents, and how many of them have each field
- the current time

The app reads the sampled documents to work out their fields; their values stay on your machine. If your
documents use data as property names, such as a map keyed by email address, those names are sent.

If the app cannot run the first answer, it sends the conversation once more for a rewrite. Responses API
requests set `store: false`. Azure OpenAI's own data handling is governed by your Azure agreement.

### What is stored locally

Connections, saved queries and AI settings are JSON files in the app's data directory. **Account keys and
the Azure OpenAI API key are stored there in plain text**, protected only by your user account's file
permissions. Use Entra ID to avoid storing a key. See [SECURITY.md](SECURITY.md).

Recreating a container with its data first saves the documents, unencrypted, to the `backups` folder in that
directory. The file is deleted once every document is restored. If any is not, the app keeps the file and
shows where it is; import it to restore the documents, then delete it yourself.

## Tech Stack

- UI: React 19, Tailwind CSS (shadcn utilities), Monaco Editor
- State: Zustand stores for connections, explorer tree, queries
- Desktop runtime: Tauri 2
- Cosmos access: `azure_data_cosmos` SDK + direct REST for list ops
- Persistence: `tauri-plugin-store` JSON stores

## Getting Started

### Prerequisites

- Node.js 22.22.2+ (22.x), 24.15+ (24.x) or 26+; CI uses 22
- Rust stable toolchain and the [Tauri system dependencies](https://v2.tauri.app/start/prerequisites/)
- Azure CLI, signed in with `az login` — required for Entra ID connections, account discovery, usage metrics, and Always Encrypted key unwrapping. Not needed for key-based connections.

### Install

```bash
npm install
```

### Dev (frontend)

```bash
npm run dev
```

### Dev (Tauri)

```bash
npm run tauri dev
```

### Production build

```bash
npm run tauri build
```

The resulting bundles are **unsigned**: distributing them without an Apple Developer ID (notarized)
and an Authenticode certificate means Gatekeeper and SmartScreen will block them on a user's machine.

### Auto-updates

The app checks `https://github.com/Cosmonaut-app/Cosmonaut/releases/latest/download/latest.json` once on
startup and offers an in-app "Update & restart" when a newer signed release is out (see
`src/components/update/UpdatePrompt.tsx`). Update packages are verified against the minisign public key in
`tauri.conf.json` → `plugins.updater.pubkey`; the matching **private** key lives outside the repo and is
supplied to the build as `TAURI_SIGNING_PRIVATE_KEY`:

```bash
export TAURI_SIGNING_PRIVATE_KEY="$(cat ~/.cosmonaut-keys/cosmonaut-updater.key)"
export TAURI_SIGNING_PRIVATE_KEY_PASSWORD=""   # set if the key has one
# ...then the tauri build above also emits the signed .sig + latest.json artifacts.
```

Publishing a release means uploading the built bundles, their `.sig` files, and a `latest.json` manifest to
the GitHub release the endpoint points at. Lose the private key and you cannot ship an update that installed
users will accept — back it up outside the repo.

### Installers and CI

Two workflows produce installers. Both build the same three targets: `aarch64-apple-darwin`,
`x86_64-apple-darwin` and `x86_64-pc-windows-msvc`.

| Workflow | Trigger | Output |
| --- | --- | --- |
| [`build-installers.yml`](.github/workflows/build-installers.yml) | manual only | unsigned `.dmg` / `-setup.exe` as workflow artifacts (14 days) |
| [`release.yml`](.github/workflows/release.yml) | a `v*` tag, or manual with an existing tag | signed, notarized bundles + `latest.json` on a **draft** GitHub release |

`release.yml` first checks that the tag matches `package.json`, `src-tauri/Cargo.toml` and
`src-tauri/tauri.conf.json`, so a release cannot ship a version nobody agrees on. Bump all three, tag,
push, then review and publish the draft.

Repository configuration it reads:

| Name | Kind | Required | Purpose |
| --- | --- | --- | --- |
| `TAURI_SIGNING_PRIVATE_KEY` (+ `_PASSWORD`) | secret | yes | signs updater artifacts |
| `APPLE_CERTIFICATE`, `APPLE_CERTIFICATE_PASSWORD`, `APPLE_SIGNING_IDENTITY`, `APPLE_TEAM_ID` | secret | optional | Developer ID signing; without it the app is signed ad hoc and macOS blocks the first launch until the user allows it |
| `APPLE_ID` + `APPLE_PASSWORD`, **or** `APPLE_API_ISSUER` + `APPLE_API_KEY` + `APPLE_API_KEY_PATH` | secret | with the above | notarization credentials — set one pair |
| `WINDOWS_CERTIFICATE`, `WINDOWS_CERTIFICATE_PASSWORD` | secret | optional | base64 `.pfx` for Authenticode; without it the Windows installer is unsigned and SmartScreen warns |

Bundle targets are pinned to `app`, `dmg` and `nsis` — no `.msi`, which the updater cannot install from and
which needs a WiX download on every run. The NSIS installer offers per-user or per-machine install and pulls
the WebView2 runtime only if the machine lacks it.

## Project Structure

```
src/
  components/       React UI components (layout, explorer, editor, results, dialogs)
  lib/              shared types, Tauri command wrappers, platform detection
  stores/           Zustand stores (connections, explorer, queries)
  styles/tokens.css design tokens, branched per platform
src-tauri/
  src/
    commands.rs           Tauri command handlers (IPC surface)
    cosmos_api.rs         data-plane seam (live impl + testable fake)
    cosmos.rs             SDK client cache
    rest_api.rs           Cosmos REST helpers
    auth.rs               Entra ID token credential
    azure_cli.rs          `az` CLI wrapper (tokens, keys, account listing)
    azure_monitor.rs      Azure Monitor metrics
    load_advisor.rs       reads load metrics into ranked findings
    dashboard.rs          account-wide metric panels, split by collection/status
    always_encrypted.rs   Always Encrypted field decryption
    ai_query/             AI Query: prompt, Azure OpenAI client, query review
    window.rs             native window materials (macOS vibrancy)
    store.rs              local persistence
    models.rs             shared Rust DTOs
    error.rs              AppError
docs/               specs and design records
```

See [`src-tauri/ARCHITECTURE.md`](src-tauri/ARCHITECTURE.md) for a per-module backend reference,
and [`ARCHITECTURE.md`](ARCHITECTURE.md) for the system-level view.

## Core Flows

### Connections

- UI calls `list_connections`, `save_connection`, `delete_connection`, `test_connection`.
- `list_cosmos_accounts_via_azure_cli` + `save_connection_via_azure_cli` create a connection from an existing `az login` session, no key paste.
- Connection keys are stored only in the Rust-side store (`connections.json`), in plain text; under Entra ID no key is stored at all.
- Frontend receives a key-free `ConnectionInfo` view.

### Queries

- Query editor collects SQL, partition key value, max items.
- Frontend invokes `execute_query`.
- Rust uses SDK client cache per connection; results are returned to the UI.
- Results are rendered in table/JSON/document/explain modes.
- Empty query execution is blocked before backend invocation.

### Saved Queries

- Saved queries are stored locally in `saved_queries.json`.
- Two scopes:
  - Connection-scoped (no database/container)
  - Collection-scoped (database + container)
- Saved queries are visible in the sidebar and can be applied to tabs.
- Query history and favorites are also stored locally for quick recall.

### Container Maintenance

- Export/import supports streaming file-based workflows.
- Recreate container preserves key container settings and can restore data.
- Duplicate container can clone settings only or settings + data.
- Restore/import/duplicate report progress during long-running operations.
- Partial failures surface actionable per-document error output in UI.

### Theme

- `next-themes` manages the theme class on `<html>`, defaulting to the system appearance.
- Monaco editor theme maps to app theme (`vs` / `vs-dark`).

## Persistence

- Connections: `connections.json` (Tauri store), including account keys in plain text
- AI Query settings: `ai_settings.json` (Tauri store), including the API key in plain text
- Saved queries: `saved_queries.json` (Tauri store)
- Query history/favorites: browser `localStorage` on the frontend

## Documentation

| Document | What it is |
| --- | --- |
| [`ARCHITECTURE.md`](ARCHITECTURE.md) | System-level architecture and data flows |
| [`src-tauri/ARCHITECTURE.md`](src-tauri/ARCHITECTURE.md) | Per-module Rust backend reference |
| [`docs/specs/vscode-parity.md`](docs/specs/vscode-parity.md) | Spec — gaps versus the Cosmos DB VS Code extension (not implemented) |
| [`docs/superpowers/`](docs/superpowers/) | Design record for the shipped native macOS UI |
| [`CONTRIBUTING.md`](CONTRIBUTING.md) | Setup, checks and pull requests |
| [`SECURITY.md`](SECURITY.md) | Reporting a vulnerability, and how keys are stored |
| [`CODE_OF_CONDUCT.md`](CODE_OF_CONDUCT.md) | How we expect people to treat each other |

## Tests

```bash
npm test                                            # frontend (vitest)
cargo test --manifest-path src-tauri/Cargo.toml     # backend
```

## Troubleshooting

- **403 on every request under Entra ID.** The account needs a *data-plane* role assignment — control-plane roles such as Owner do not grant data access. The error message names the `az` command that fixes it.
- If queries don’t show up in the sidebar, ensure the active connection is selected (connection-scoped saves load per connection).
- If a container is missing, refresh the explorer before applying a saved query.

## Contributing

Bug reports, ideas and pull requests are welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md). Report
security problems privately, as described in [SECURITY.md](SECURITY.md).

## License

Cosmonaut is licensed under the [Apache License 2.0](LICENSE). You can use, modify and redistribute it for
any purpose, including commercially, under the terms of that license. There are no license keys, accounts
or paid tiers.

Packaged builds include the licenses of the third-party software they contain; select **Licenses** in the
status bar to read them. `npm run notices` generates them from the lockfiles during `tauri build`.

The license does not cover the Cosmonaut name and logo (section 6, Trademarks). If you distribute a
modified version, give it a different name and logo.
