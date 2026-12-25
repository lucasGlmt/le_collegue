#!/bin/sh
# Prepares the next version on develop, and opens its pull request to main. Once it is
# merged, the CI publishes everything. The version is found from the messages of commits, or
# given: `just release 2.0.0`.
#
# This needs `gh`, signed in, and `git-cliff`.
set -eu
cd "$(dirname "$0")/.."

fail() {
    echo "$1" >&2
    exit 1
}

current() {
    sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml
}

[ "$(git branch --show-current)" = develop ] || fail "Place-toi sur develop."
[ -z "$(git status --porcelain)" ] || fail "Des changements ne sont pas commités."
# Not all tags: app-latest, of before versions, used to move.
git fetch --quiet origin '+refs/heads/*:refs/remotes/origin/*' 'refs/tags/v*:refs/tags/v*'
git merge-base --is-ancestor origin/develop HEAD || fail "Récupère d'abord les commits de develop."
# Its merge commits hold the tags of versions.
git merge --quiet --no-edit origin/main

# Only what is not in the last version, whatever the dates: it may have been committed before
# that version was published.
last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' 2> /dev/null || true)
[ -z "$last" ] || [ -n "$(git log --oneline "$last..HEAD" --no-merges)" ] ||
    fail "Rien à publier depuis la version ${last#v}."

version=${1:-}
if [ -z "$version" ]; then
    if git rev-parse --quiet --verify "refs/tags/v$(current)" > /dev/null; then
        version=$(git cliff --bumped-version "$last..HEAD" 2> /dev/null | sed 's/^v//')
    else
        # Changed by hand, and not released yet.
        version=$(current)
    fi
fi
echo "$version" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+$' || fail "Version invalide : $version"
! git rev-parse --quiet --verify "refs/tags/v$version" > /dev/null ||
    fail "Rien à publier : la version $version existe déjà."

# Nothing was changed before: a failure leaves nothing behind.
undo() {
    echo "La version $version n'est pas prête : rien n'a été gardé." >&2
    git reset --quiet --hard
    git clean --quiet --force CHANGELOG.md Cargo.toml.old
}
trap undo EXIT
sed -i.old "s/^version = \".*\"$/version = \"$version\"/" Cargo.toml
rm Cargo.toml.old
cargo update --quiet --workspace
# What installed apps rely on. This fails if they would no longer work.
cargo test --quiet -p api --test compatibility
UPDATE_OPENAPI=1 cargo test --quiet -p api --test compatibility
if [ -n "$last" ]; then
    git cliff --tag "v$version" --prepend CHANGELOG.md "$last..HEAD"
else
    git cliff --tag "v$version" --output CHANGELOG.md
fi
notes=$(.github/notes.sh "$version")

git add Cargo.toml Cargo.lock CHANGELOG.md api/openapi.json
git commit --quiet -m "chore: release $version"
trap - EXIT
git push --quiet origin develop
gh pr create --base main --head develop --title "Version $version" --body "$notes"
echo "Fusionne cette pull request pour publier la version $version."
