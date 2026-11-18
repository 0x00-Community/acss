#!/usr/bin/env bash
# The per-batch gate (docs/verification.md "每一批的关"): format, lints, tests, then both WPT judges call by call
# against the accepted baseline; a call that passed before and fails now stops it.
#   gate.sh check    run everything, compare with target/judge/*-calls.base
#   gate.sh accept   make the last check's results the baseline and copy the summaries to results/stage3 (commit them with the batch)
# Needs WPT_DIR (default ~/Code/dopame/_local/wpt), UA_SHEET (default target/judge/default.css) and the recording
# target/judge/wpt-values.json (bun scripts/judge/wpt-values.ts $WPT_DIR target/judge/wpt-values.json).
set -euo pipefail
cd "$(dirname "$0")/../.."
J=target/judge
export WPT_DIR=${WPT_DIR:-$HOME/Code/dopame/_local/wpt} UA_SHEET=${UA_SHEET:-$J/default.css} WPT_VALUES=${WPT_VALUES:-$J/wpt-values.json}
case "${1:-check}" in
  accept)
    for k in values computed; do cp "$J/$k-calls.new" "$J/$k-calls.base"; cp "$J/$k-summary.new.json" "results/stage3/wpt-$k.json"; done
    echo "baseline updated" ;;
  check)
    cargo fmt --all --check
    cargo clippy --all-targets > "$J/gate-clippy.log" 2>&1 || true
    if grep -E "^(warning|error)" "$J/gate-clippy.log"; then echo "clippy is not clean ($J/gate-clippy.log)"; exit 1; fi
    cargo test > "$J/gate-test.log" 2>&1 || true
    if grep -E "FAILED|panicked|[1-9][0-9]* failed|^error" "$J/gate-test.log"; then echo "cargo test failed ($J/gate-test.log)"; exit 1; fi
    grep -c "^test result: ok" "$J/gate-test.log" | sed 's/^/test binaries ok: /'
    WPT_VALUES_CALLS=$J/values-calls.new WPT_VALUES_SUMMARY=$J/values-summary.new.json cargo test --test wpt_values -- --ignored --nocapture 2>&1 | grep -E "^judged|^WPT value"
    WPT_COMPUTED_CALLS=$J/computed-calls.new WPT_COMPUTED_SUMMARY=$J/computed-summary.new.json cargo test --test wpt_computed -- --ignored --nocapture 2>&1 | grep -E "^judged|^expected|engine" | head -4
    python3 - "$J" <<'PY'
import sys, collections
j = sys.argv[1]; bad = 0
for kind in ("values", "computed"):
    try: base = open(f"{j}/{kind}-calls.base").read().splitlines()
    except FileNotFoundError:
        print(f"{kind}: no baseline yet"); continue
    new = open(f"{j}/{kind}-calls.new").read().splitlines()
    def index(lines):
        seen = collections.Counter(); out = {}
        for line in lines:
            key, _, status = line.rpartition("\t")
            seen[key] += 1; out[(key, seen[key])] = status
        return out
    b, n = index(base), index(new)
    ok = lambda s: s.startswith("pass")
    worse = [k for k in b if ok(b[k]) and k in n and not ok(n[k])]
    gone = [k for k in b if ok(b[k]) and k not in n]
    better = sum(1 for k in n if ok(n[k]) and not ok(b.get(k, "")))
    print(f"{kind}: {sum(map(ok, b.values()))} -> {sum(map(ok, n.values()))} passing; newly passing {better}, pass->fail {len(worse)}, passing calls gone {len(gone)}")
    for k in (worse + gone)[:40]: print("  REGRESSED", k[0][:300])
    bad += len(worse) + len(gone)
sys.exit(1 if bad else 0)
PY
    ;;
esac
