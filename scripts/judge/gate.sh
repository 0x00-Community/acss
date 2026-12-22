#!/usr/bin/env bash
# The per-batch gate (docs/verification.md "每一批的关"): format, lints and tests, then the WPT judges against
# tests/expectations (scripts/wpt/judge.sh).
#   gate.sh check    run everything
#   gate.sh accept   rewrite the expectation files and the summaries in results/ (commit them with the batch)
# WPT_DIR uses an existing WPT checkout at scripts/wpt/revision instead of fetching the parts the judges read.
set -euo pipefail
cd "$(dirname "$0")/../.."
case "${1:-check}" in
  accept) scripts/wpt/judge.sh update ;;
  check)
    cargo fmt --all --check
    cargo clippy --locked --all-targets -- -D warnings
    cargo test --locked
    scripts/wpt/judge.sh
    ;;
  *) echo "usage: scripts/judge/gate.sh [check|accept]" >&2; exit 2 ;;
esac
