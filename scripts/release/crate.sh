#!/usr/bin/env bash
# Package, and with `publish` publish, the acss crate for a v<version> tag on ces.
#   crate.sh check TAG    check the tag, package and build the crate, run the tests; publish nothing
#   crate.sh publish TAG  package the tagged crate without building, publish it (CARGO_REGISTRY_TOKEN)
#                         and check that crates.io serves exactly that crate
set -euo pipefail
fail() { echo "acss release: $*" >&2; exit 1; }

mode=${1:-}
tag=${2:-}
[[ $mode == check || $mode == publish ]] || fail 'usage: crate.sh check|publish TAG'
[[ $tag =~ ^v(0\.0\.[0-9]+)$ ]] || fail "invalid tag $tag"
version=${BASH_REMATCH[1]}

sha=$(git rev-parse HEAD)
[[ $sha == "$(git rev-parse "refs/tags/$tag^{commit}")" ]] || fail 'checkout does not match the tag'
[[ $(git cat-file -t "refs/tags/$tag") == tag ]] || fail "$tag must be an annotated tag"
git merge-base --is-ancestor "$sha" refs/remotes/origin/ces || fail 'tag is not on ces'
[[ -z $(git status --porcelain --untracked-files=no) ]] || fail 'the checkout has local changes'

manifest=$(cargo metadata --no-deps --format-version 1)
jq -e --arg v "$version" '.packages[0] | .name == "acss" and .version == $v' <<< "$manifest" >/dev/null ||
  fail "the tag $tag must match the version in Cargo.toml"

# one resolve for this job: the package and the publish below use the same lock
cargo generate-lockfile
cargo package --list --locked > "$RUNNER_TEMP/acss.files"
if grep -Ei '(^|/)(\.env|[^/]+\.(pem|key)|target|node_modules|\.git)(/|$)' "$RUNNER_TEMP/acss.files"; then
  fail 'unexpected files in the crate'
fi
for file in LICENSE build.rs src/lib.rs properties/longhands.toml properties/shorthands.toml; do
  grep -qx "$file" "$RUNNER_TEMP/acss.files" || fail "the crate lacks $file"
done

if [[ $mode == check ]]; then
  cargo package --locked
  cargo test --locked
  echo "Checked acss $version at $sha"
  exit 0
fi

cargo package --locked --no-verify
crate="${CARGO_TARGET_DIR:-target}/package/acss-$version.crate"
expected=$(sha256sum "$crate" | cut -d' ' -f1)
echo "Packaged acss $version at $sha ($expected)"

index() {
  curl -fsSL --retry 3 --connect-timeout 10 https://index.crates.io/ac/ss/acss |
    jq -sr --arg v "$version" '.[] | select(.vers == $v)
      | if .yanked then error("acss \($v) is yanked") else .cksum end'
}
registered=$(index)
if [[ -z $registered ]]; then
  [[ -n ${CARGO_REGISTRY_TOKEN:-} ]] || fail 'no crates.io token'
  cargo publish --locked --no-verify
  for _ in {1..20}; do
    registered=$(index)
    [[ -n $registered ]] && break
    sleep 15
  done
fi
[[ $registered == "$expected" ]] ||
  fail "crates.io has acss $version as ${registered:-nothing}, the tagged crate is $expected"
scratch=$(mktemp -d)
trap 'rm -rf "$scratch"' EXIT
curl -fsSL --retry 3 --connect-timeout 10 -o "$scratch/acss.crate" "https://static.crates.io/crates/acss/acss-$version.crate"
[[ $(sha256sum "$scratch/acss.crate" | cut -d' ' -f1) == "$expected" ]] || fail 'the crates.io download differs'
echo "Verified crates.io acss $version at $sha ($expected)"
