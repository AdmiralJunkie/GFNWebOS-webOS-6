#!/usr/bin/env bash
# Tags a version that is ready, for the Release workflow (.github/workflows/release.yml): checks that
# everything is in place, then pushes the annotated tag vX.Y.Z. Prints the tag's commit.
#   scripts/tag-release.sh X.Y.Z
# The commit is the tip of the branch release-X.Y.Z if there is one, otherwise of main.
set -euo pipefail

version="${1:-}"
version="${version#v}"
tag="v$version"
fail() { echo "$*" >&2; exit 1; }

[[ "$version" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]] || fail "\"$version\" is not a version like 1.4.6"

git fetch --quiet --tags origin '+refs/heads/*:refs/remotes/origin/*'
branch="release-$version"
git rev-parse --quiet --verify "origin/$branch" >/dev/null || branch=main
commit="$(git rev-parse "origin/$branch^{commit}")"

packaged="$(git show "$commit:pkg/appinfo.json" | python3 -c 'import json, sys; print(json.load(sys.stdin)["version"])')"
[[ "$packaged" == "$version" ]] || fail "$branch is version $packaged, not $version: run scripts/bump-version.sh $version first"

section() {
  git show "$commit:CHANGELOG.md" | awk -v v="$1" '
    /^## / { on = index($0, "[" v "]") > 0; next }
    on'
}
# A branch that has moved on still carries the last version's number until the next one is set.
[[ -z "$(section Unreleased | tr -d '[:space:]')" ]] ||
  fail "$branch has notes under [Unreleased], so it is past $version: move them into its section, or release from a branch named release-$version"
notes="$(section "$version")"
for language in English Español; do
  grep -qx "### $language" <<<"$notes" || fail "CHANGELOG.md on $branch has no notes for $version under \"### $language\""
done

if tagged="$(git rev-parse --quiet --verify "refs/tags/$tag^{commit}")"; then
  # A run that stopped between the tag and the build can be started again; a moved branch can't.
  [[ "$tagged" == "$commit" ]] || fail "$tag already exists, on another commit ($tagged)"
  echo "$tag already exists on this commit" >&2
else
  # The app and the Homebrew Channel offer the latest release, so an older number would take its place.
  newest="$(git tag --list 'v[0-9]*' | sed 's/^v//' | sort -V | tail -1)"
  [[ -z "$newest" || "$(printf '%s\n' "$newest" "$version" | sort -V | tail -1)" == "$version" ]] ||
    fail "$version is older than the latest tag, v$newest"
  git tag -a "$tag" -m "GFNwebOS $version" "$commit"
  git push --quiet origin "refs/tags/$tag"
  echo "tagged $branch as $tag" >&2
fi
echo "$commit"
