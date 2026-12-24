#!/bin/sh
# Checks that the documentation stays short and that its links lead somewhere.
# Links are read in the site: build it before with `mdbook build docs`.
set -eu
cd "$(dirname "$0")/.."
MAX=100
status=0

for page in docs/src/*.md; do
    lines=$(wc -l < "$page")
    if [ "$lines" -gt "$MAX" ]; then
        echo "$page has $lines lines, more than $MAX: shorten it" >&2
        status=1
    fi
    name=$(basename "$page")
    if [ "$name" != SUMMARY.md ] && ! grep -q "($name)" docs/src/SUMMARY.md; then
        echo "$page is not in SUMMARY.md" >&2
        status=1
    fi
done

# Those to other pages and to titles.
for page in docs/src/*.md; do
    for link in $(grep -oE '\]\([^) ]+\)' "$page" | sed 's/^](//; s/)$//' | grep -v '^http' || true); do
        file=${link%%#*}
        file=${file:-$(basename "$page")}
        html=target/docs/${file%.md}.html
        if [ ! -f "docs/src/$file" ]; then
            echo "$page: $link does not exist" >&2
            status=1
        elif [ "$link" != "${link#*#}" ] && ! grep -q "id=\"${link#*#}\"" "$html"; then
            echo "$page: $link leads to no title" >&2
            status=1
        fi
    done
done
exit $status
