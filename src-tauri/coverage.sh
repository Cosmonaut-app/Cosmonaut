#!/usr/bin/env bash
#
# Canonical coverage run for the Rust backend.
#
# Excluded from the report, with reasons:
#
#   fake_cosmos_api.rs  A test double. Its unused scripting helpers are dead by
#                       design, and measuring a test helper says nothing about
#                       how well the product is covered.
#   lib.rs / main.rs    Tauri bootstrap: builder wiring and the entry point.
#                       Executing them means launching a real desktop app.
#   window.rs           Native window configuration (macOS vibrancy), which has
#                       no behaviour outside a live window.
#
# Everything else — commands, the Cosmos seam, REST signing, models, store,
# auth — is measured.
set -euo pipefail

cd "$(dirname "$0")"

exec cargo llvm-cov \
  --ignore-filename-regex '(fake_cosmos_api|lib|main|window)\.rs$' \
  "$@"
