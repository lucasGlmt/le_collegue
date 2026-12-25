#!/bin/sh
# Builds the macOS app and adds it to the release that the CI made for this version.
# This needs `gh`, signed in to an account that can write to the repository.
set -eu
cd "$(dirname "$0")/../.."

fail() {
    echo "$1" >&2
    exit 1
}

tag="v$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)"
case "$tag" in
    *-rc.*) branch=develop ;;
    *) branch=main ;;
esac
[ "$(git branch --show-current)" = "$branch" ] || fail "Place-toi sur $branch pour publier $tag."
[ -z "$(git status --porcelain)" ] || fail "Des changements ne sont pas commités."

# The app must be the one of the other files, and of the image of the server.
check() {
    released=$(gh api "repos/{owner}/{repo}/commits/tags/$tag" --jq .sha) ||
        fail "La release $tag n'existe pas encore : attends la fin de la CI."
    [ "$released" = "$(git rev-parse HEAD)" ] ||
        fail "La release $tag est celle du commit $released, pas du tien : pousse ou récupère les commits, puis attends la fin de la CI."
}

check
app/macos/build.sh
"target/macos/Le Collègue.app/Contents/MacOS/le-collegue" --version
# The CI may have published another one meanwhile.
check

files=$(mktemp -d)
trap 'rm -rf "$files"' EXIT
gh release download "$tag" --pattern SHA256SUMS --dir "$files"
grep -v 'le-collegue-macos-' "$files/SHA256SUMS" > "$files/others" || true
(cd target/macos && shasum -a 256 -- *.dmg) | cat "$files/others" - > "$files/SHA256SUMS"
gh release upload "$tag" --clobber target/macos/*.dmg "$files/SHA256SUMS"
echo "Publiée dans la release $tag."
