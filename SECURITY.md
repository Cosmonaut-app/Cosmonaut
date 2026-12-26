# Security

## Reporting a vulnerability

Report it privately through
[GitHub private vulnerability reporting](https://github.com/Cosmonaut-app/Cosmonaut/security/advisories/new).
Do not open a public issue, pull request or discussion.

Include the app version, your operating system, steps to reproduce, and what an attacker gains. Leave out
real keys, connection strings, tokens and document data. If you exposed a real key while testing, rotate it.

This is a volunteer project, so we do not promise a response time. We will discuss the fix and its disclosure
with you in the advisory.

## Supported versions

Only the latest release gets security fixes. Before the first release, that means the `main` branch.

## Scope

In scope, for example:

- a stored Cosmos DB account key, Azure OpenAI API key or Entra ID token reaching the frontend, a log, an
  error message, or a host it is not meant for
- document content running code in the app, or reaching backend commands
- certificate checks being skipped for an endpoint that is not a local emulator
- installing an update that the project did not sign
- a write that corrupts data in an Always Encrypted container
- a flaw in the build or release workflows

Out of scope:

- vulnerabilities in Azure, the Azure CLI or GitHub; report those to their vendors
- attacks that need control of your user account or administrator access, given the storage described below
- missing code signing on a build described as unsigned

## How credentials are stored

**Account keys are stored in plain text.** Connections are saved in `connections.json`, and AI Query settings
in `ai_settings.json`, in the app's data directory:

- macOS: `~/Library/Application Support/com.cosmonaut.desktop/`
- Windows: `%APPDATA%\com.cosmonaut.desktop\`

The app does not encrypt these files, use the system keychain, or tighten their file permissions. Any program
running as you, and any backup of that directory, can read the keys.

The stored keys are read only by the Rust backend. The frontend handles a key when you type it in, but the
backend never sends a saved one back.

To limit the risk:

- Use Microsoft Entra ID for connections and AI Query. The app then stores no key; it asks the Azure CLI for
  tokens and keeps them in memory.
- If you need a key, turn on full-disk encryption, and rotate the key if the machine or a backup may be
  compromised.

Saved queries, and the query history and favorites in the webview's local storage, are also unencrypted and
can contain values you typed into a query.

[Network access and privacy](README.md#network-access-and-privacy) in the README lists every host the app
contacts and what AI Query sends.
