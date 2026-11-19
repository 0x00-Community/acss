#!/bin/bash
# Same-machine restyle comparison, acss build(s) against stylo (docs/incremental.md 「数字」).
# Interleaves the engines per page, REPS repetitions, all on one pinned core, logging /proc/loadavg around each process.
#   ACSS_TARGETS  "name:cargo-target-dir ..."  built with: cargo test --release --test bench_restyle --no-run
#   BLITZ_TARGET  cargo target dir of blitz with blitz-restyle-bench.patch applied, built with:
#                 cargo test --release -p blitz-dom --lib --no-run
#   PAGES_DIR     directory of <page>.html;  PAGES  page names (default: synthetic wikipedia stripe tailwind mdn)
#   UA_SHEET      blitz's packages/blitz-dom/assets/default.css (acss gets the same UA sheet)
#   OUT REPS CORE BENCH_RUNS  output directory, repetitions (3), core for taskset (6), runs per operation (101)
set -u
OUT=${OUT:-results-$(date +%H%M)}
REPS=${REPS:-3}
CORE=${CORE:-6}
export BENCH_RUNS=${BENCH_RUNS:-101} UA_SHEET
BLITZ=$(find "$BLITZ_TARGET"/release/deps -maxdepth 1 -type f -perm -u+x -name 'blitz_dom-*' | head -1)
mkdir -p "$OUT"
echo "targets=$ACSS_TARGETS blitz=$BLITZ runs=$BENCH_RUNS core=$CORE" > "$OUT/info"
for rep in $(seq 1 "$REPS"); do
  for page in ${PAGES:-synthetic wikipedia stripe tailwind mdn}; do
    for spec in $ACSS_TARGETS stylo; do
      name=${spec%%:*}
      echo "LOAD before $rep $page $name $(cat /proc/loadavg)" >> "$OUT/load"
      if [ "$name" = stylo ]; then
        BENCH_PAGES=$PAGES_DIR/$page.html taskset -c "$CORE" "$BLITZ" --ignored --nocapture --test-threads 1 cmp_bench::cmp_bench > "$OUT/stylo-$page-$rep.txt" 2>&1
      else
        bin=$(find "${spec#*:}"/release/deps -maxdepth 1 -type f -perm -u+x -name 'bench_restyle-*' | head -1)
        BENCH_PAGES=$PAGES_DIR/$page.html taskset -c "$CORE" "$bin" --ignored --nocapture --test-threads 1 restyle_bench \
          | sed "s/^RESULT acss /RESULT $name /;s/META acss /META $name /" > "$OUT/$name-$page-$rep.txt" 2>&1
      fi
      rc=$?
      echo "LOAD after $rep $page $name $(cat /proc/loadavg) rc=$rc" >> "$OUT/load"
    done
  done
done
echo DONE >> "$OUT/load"
