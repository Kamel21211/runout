#!/usr/bin/env bash
# Prints the text of a release: what changed, then which file to get.
# Usage: release-notes.sh v1.2.0 owner/repo
set -euo pipefail
tag="$1"
here="$(dirname "$0")"
changes="$(awk -v heading="## ${tag#v}" '{ sub(/\r$/, "") } /^## / { on = ($0 == heading); next } on' "$here/../CHANGELOG.md")"
if [ -n "$changes" ]; then
  printf "## What's new\n%s\n\n" "$changes"
fi
sed "s#{BASE}#https://github.com/$2/releases/download/$tag#g" "$here/release-downloads.md"
