#!/usr/bin/env bash
# Runs every WPT judge that needs no host (docs/verification.md) and compares each with its file in tests/expectations.
# A call that stops passing, a listed one that starts passing and a call that is gone all fail.
#   judge.sh           compare
#   judge.sh update    rewrite the expectation files, results/stage3 and results/stage5 (commit them with the change)
set -euo pipefail
cd "$(dirname "${BASH_SOURCE[0]}")/../.."
case ${1:-check} in
  check) ;;
  update)
    export WPT_EXPECTATIONS=update
    export WPT_VALUES_SUMMARY=$PWD/results/stage3/wpt-values.json WPT_COMPUTED_SUMMARY=$PWD/results/stage3/wpt-computed.json
    export WPT_INTERPOLATION_SUMMARY=$PWD/results/stage5/wpt-interpolation.json
    ;;
  *) echo "usage: scripts/wpt/judge.sh [update]" >&2; exit 2 ;;
esac
inputs=$(scripts/wpt/inputs.sh)
export WPT_DIR=${WPT_DIR:-$inputs/wpt} UA_SHEET=$inputs/default.css
export WPT_VALUES=$inputs/wpt-values.json WPT_INTERPOLATION=$inputs/wpt-interpolation.json
cargo test --locked --no-fail-fast --test wpt_values --test wpt_computed --test wpt_interpolation --test wpt_registered \
  --test wpt_selector_parsing --test wpt_selectors -- --ignored
