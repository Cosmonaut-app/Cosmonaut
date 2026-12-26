# Contributing

Bug reports, ideas and pull requests are welcome. For anything larger than a small fix, open an issue
first so we can agree on the approach before you spend time on it.

Do not report security problems in an issue or pull request. See [SECURITY.md](SECURITY.md).

## Setup

You need the [prerequisites in the README](README.md#prerequisites): Node.js, a stable Rust toolchain with
`rustfmt` and `clippy`, and the Tauri system dependencies. The Azure CLI is only needed to try the features
that use it.

```bash
npm install            # also installs the git hooks
npm run tauri dev      # the desktop app
npm run dev            # the frontend alone; backend commands do not work in a browser
```

## Checks

The pre-push hook ([`.husky/pre-push`](.husky/pre-push)) runs these, and so does CI:

```bash
npm run check
npm run test:coverage
npm run build
npm run notices
cargo fmt --all --manifest-path src-tauri/Cargo.toml -- --check
cargo clippy --manifest-path src-tauri/Cargo.toml --locked --all-targets --all-features -- -D warnings
cargo test --manifest-path src-tauri/Cargo.toml --locked --all-features
```

The pre-commit hook runs only the first and the fourth. `npm run check -- --write` fixes most Biome findings.

## Tests

Add tests for the behavior you change. `npm run test:coverage` fails if frontend coverage drops below the
thresholds in [`vite.config.ts`](vite.config.ts).

Tests must pass without an Azure account, an `az login` or the Cosmos DB emulator. Backend tests use
`FakeCosmosApi` ([`src-tauri/src/fake_cosmos_api.rs`](src-tauri/src/fake_cosmos_api.rs)), a scripted AI
provider, or a local HTTP server.

A few existing tests do run `az`, and accept either outcome. If you are signed in, they make read-only calls
to Azure with your session. Run `az logout` first, or set `COSMONAUT_AZ_PATH=/nonexistent`, to avoid that.

Never put real endpoints, keys or document data in tests, fixtures or screenshots.

## Finding your way around

- [`ARCHITECTURE.md`](ARCHITECTURE.md): how the frontend, backend and Azure fit together
- [`src-tauri/ARCHITECTURE.md`](src-tauri/ARCHITECTURE.md): the Rust backend, module by module
- `src/components`, `src/stores`, `src/lib`: React UI, Zustand stores, Tauri command wrappers
- `src-tauri/src/commands.rs`: every command the frontend can call

Keep stored keys on the Rust side. Nothing returned to the frontend or written to a log or error message may
contain one. A change that contacts a new host must also update
[Network access and privacy](README.md#network-access-and-privacy).

## Commits and pull requests

- Branch from `main` and open the pull request against `main`.
- Use [Conventional Commits](https://www.conventionalcommits.org/), as in `git log`:
  `fix(metrics): split metric reads by the aggregations each one supports`. Common types are `feat`, `fix`,
  `docs`, `test` and `ci`.
- Keep a pull request to one change, and explain why it is needed. Add screenshots for UI changes.

## License

Contributions are accepted under the project's own license, [Apache-2.0](LICENSE), as section 5 of the
license sets out. There is no contributor license agreement to sign. Only submit work you have the right to
contribute.
