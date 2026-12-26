#!/bin/sh
# Prints what CHANGELOG.md says about a version.
set -eu
cd "$(dirname "$0")/.."

notes=$(awk -v version="$1" '/^## /{ is_wanted = $2 == version; next } is_wanted' CHANGELOG.md)
[ -n "$notes" ] || {
    echo "CHANGELOG.md ne dit rien de la version $1 : lance \`just candidate\` ou \`just release\`." >&2
    exit 1
}
echo "$notes"
