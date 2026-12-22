#!/usr/bin/env bash
# Puts the inputs of the WPT judges (docs/verification.md) into a directory and prints it:
#   wpt/                      the parts of WPT the judges read, at scripts/wpt/revision
#   default.css               acdom's UA sheet, at the acrender commit scripts/wpt/ua-sheet-revision
#   wpt-values.json, wpt-interpolation.json   the helper calls recorded from that checkout
# WPT_INPUTS names the directory; the default is .ci-cache beside the checkout where that exists (the self-hosted
# runners), else target/wpt-inputs. WPT_DIR uses an existing full checkout instead of fetching one.
set -euo pipefail
here=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$here/../.." && pwd)
revision=$(<"$here/revision")
ua_revision=$(<"$here/ua-sheet-revision")

if [[ -z ${WPT_INPUTS:-} ]]; then
  WPT_INPUTS=$root/target/wpt-inputs
  if [[ -d $root/../.ci-cache ]]; then WPT_INPUTS=$(cd "$root/../.ci-cache" && pwd)/wpt-inputs; fi
fi
mkdir -p "$WPT_INPUTS"
inputs=$(cd "$WPT_INPUTS" && pwd)

wpt=${WPT_DIR:-$inputs/wpt}
parts=(/css/ /svg/ /scroll-animations/ /common/ /web-animations/testcommon.js
  /dom/nodes/ParentNode-querySelector-All-content.html /dom/nodes/selectors.js)
if [[ -n ${WPT_DIR:-} ]]; then
  at=$(git -C "$wpt" rev-parse HEAD)
  if [[ $at != "$revision" ]]; then
    echo "WPT_DIR is at $at, not at $revision (scripts/wpt/revision)" >&2
    exit 1
  fi
elif [[ $(cat "$inputs/wpt.complete" 2>/dev/null) != "$revision ${parts[*]}" ]]; then
  echo "fetching WPT $revision" >&2
  rm -f "$inputs/wpt.complete"
  git init -q "$wpt"
  git -C "$wpt" config remote.origin.url https://github.com/web-platform-tests/wpt.git
  git -C "$wpt" config remote.origin.promisor true
  git -C "$wpt" config remote.origin.partialclonefilter blob:none
  git -C "$wpt" sparse-checkout set --no-cone "${parts[@]}"
  git -C "$wpt" fetch -q --depth 1 --filter=blob:none origin "$revision"
  git -C "$wpt" -c advice.detachedHead=false checkout -q --force "$revision"
  echo "$revision ${parts[*]}" > "$inputs/wpt.complete"
fi

if [[ ! -s $inputs/default.css || $(cat "$inputs/default.css.revision" 2>/dev/null) != "$ua_revision" ]]; then
  echo "fetching acdom's UA sheet at $ua_revision" >&2
  curl -fsSL --retry 3 --max-time 60 -o "$inputs/default.css.new" \
    "https://raw.githubusercontent.com/0x00-Community/acrender/$ua_revision/packages/acdom/assets/default.css"
  mv "$inputs/default.css.new" "$inputs/default.css"
  echo "$ua_revision" > "$inputs/default.css.revision"
fi

bun "$here/wpt-values.ts" "$wpt" "$inputs/wpt-values.json" >&2 &
values=$!
bun "$here/wpt-values.ts" "$wpt" "$inputs/wpt-interpolation.json" interpolation >&2
wait "$values"

echo "$inputs"
