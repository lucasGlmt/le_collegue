#!/bin/sh
# Prepares a version on develop, which the CI then publishes:
#
# - `just candidate` makes a version to test, such as 1.1.0-rc.1, published from develop;
# - `just release` opens the pull request to main, which publishes 1.1.0 once merged.
#
# The number is found from the messages of commits, or given: `just candidate 2.0.0`.
#
# This needs `gh`, signed in, and `git-cliff`.
set -eu
cd "$(dirname "$0")/.."
kind=$1

fail() {
    echo "$1" >&2
    exit 1
}

# Goes on only if the human wants to.
confirm() {
    printf '%s\nContinuer quand même ? [o/N] ' "$1" >&2
    read -r answer || answer=
    [ "$answer" = o ] || fail "Arrêté : rien n'a changé."
}

exists() {
    git rev-parse --quiet --verify "refs/tags/v$1" > /dev/null
}

# Issues of the milestone that no commit since the last version closes.
missing_issues() {
    git log --format=%B ${last:+"$last..HEAD"} |
        grep -ioE '\b(close[sd]?|fix(e[sd])?|resolve[sd]?):? #[0-9]+' |
        grep -oE '[0-9]+$' | sort -u > "$files/closed" || true
    gh issue list --milestone "$version" --state open --limit 500 --json number,title \
        --jq '.[] | "\(.number)\t\(.title)"' > "$files/open"
    awk -F '\t' 'NR == FNR { closed[$1]; next } !($1 in closed) { print "  #" $1 " " $2 }' \
        "$files/closed" "$files/open"
}

case "$kind" in candidate | release) ;; *) fail "Inconnu : $kind" ;; esac
[ "$(git branch --show-current)" = develop ] || fail "Place-toi sur develop."
[ -z "$(git status --porcelain)" ] || fail "Des changements ne sont pas commités."
# Not all tags: app-latest, of before versions, used to move.
git fetch --quiet origin '+refs/heads/*:refs/remotes/origin/*' 'refs/tags/v*:refs/tags/v*'
git merge-base --is-ancestor origin/develop HEAD || fail "Récupère d'abord les commits de develop."
# Its merge commits hold the tags of versions.
git merge --quiet --no-edit origin/main

files=$(mktemp -d)
trap 'rm -rf "$files"' EXIT

# Only what is not in the last version, whatever the dates: it may have been committed before
# that version was published.
last=$(git describe --tags --abbrev=0 --match 'v[0-9]*' --exclude '*-rc.*' 2> /dev/null || true)
[ -z "$last" ] || [ -n "$(git log --oneline "$last..HEAD" --no-merges)" ] ||
    fail "Rien à publier depuis la version ${last#v}."

current=$(sed -n 's/^version = "\(.*\)"$/\1/p' Cargo.toml)
version=${2:-}
if [ -z "$version" ]; then
    version=$(git cliff --bumped-version ${last:+"$last..HEAD"} 2> /dev/null | sed 's/^v//')
    # The one being tested, or changed by hand, unless new commits need more.
    if ! exists "${current%-rc.*}"; then
        version=$(printf '%s\n' "$version" "${current%-rc.*}" | sort -V | tail -1)
    fi
fi
echo "$version" | grep -qE '^[0-9]+\.[0-9]+\.[0-9]+$' || fail "Version invalide : $version"
! exists "$version" || fail "Rien à publier : la version $version existe déjà."

tested=$(git tag --list "v$version-rc.*" --sort=version:refname | tail -1)
case "$current" in
    "$version"-rc.*)
        exists "$current" ||
            fail "La $current n'est pas encore publiée : attends la CI de develop. Si elle a échoué, pousse une correction : la même candidate sera publiée."
        ;;
esac

milestone=$(gh api "repos/{owner}/{repo}/milestones?per_page=100" --jq ".[] | select(.title == \"$version\") | .title")
[ -n "$milestone" ] || confirm "Aucune milestone ouverte ne s'appelle $version."

if [ "$kind" = candidate ]; then
    [ -z "$tested" ] || [ -n "$(git log --oneline "$tested..HEAD" --no-merges)" ] ||
        fail "Rien de nouveau depuis la ${tested#v}."
    number=${tested##*-rc.}
    full="$version-rc.$((${number:-0} + 1))"
else
    full=$version
    if [ -n "$milestone" ]; then
        missing=$(missing_issues)
        [ -z "$missing" ] || confirm "Issues de la milestone $version qu'aucun commit ne ferme :
$missing"
    fi
    if [ -z "$tested" ]; then
        confirm "Aucune candidate de la $version n'a été publiée pour être testée."
    elif ! git diff --quiet "$tested" HEAD -- . ':!docs' ':!*.md'; then
        confirm "Le code a changé depuis la ${tested#v} : ce qui a été testé n'est pas ce qui sera publié."
    fi
fi

# Nothing was changed before: a failure leaves nothing behind.
undo() {
    rm -rf "$files"
    echo "La version $full n'est pas prête : rien n'a été gardé." >&2
    git reset --quiet --hard
    git clean --quiet --force CHANGELOG.md Cargo.toml.old
}
trap undo EXIT
sed -i.old "s/^version = \".*\"$/version = \"$full\"/" Cargo.toml
rm Cargo.toml.old
cargo update --quiet --workspace
# What installed apps rely on. This fails if they would no longer work.
cargo test --quiet -p api --test compatibility
if [ "$kind" = release ]; then
    UPDATE_OPENAPI=1 cargo test --quiet -p api --test compatibility
fi
if [ -n "$last" ]; then
    # This replaces what was said about candidates.
    awk '/^## /{ is_candidate = $2 ~ /-rc\./ } !is_candidate' CHANGELOG.md > "$files/changelog"
    cp "$files/changelog" CHANGELOG.md
    git cliff --tag "v$full" --prepend CHANGELOG.md "$last..HEAD"
else
    git cliff --tag "v$full" --output CHANGELOG.md
fi
notes=$(.github/notes.sh "$full")

git add Cargo.toml Cargo.lock CHANGELOG.md api/openapi.json
git commit --quiet -m "chore: release $full"
trap 'rm -rf "$files"' EXIT
git push --quiet origin develop
if [ "$kind" = candidate ]; then
    echo "La CI de develop publie la $full, si ses tests passent."
else
    gh pr create --base main --head develop --title "Version $full" --body "$notes" \
        ${milestone:+--milestone "$milestone"}
    echo "Fusionne cette pull request pour publier la version $full."
fi
