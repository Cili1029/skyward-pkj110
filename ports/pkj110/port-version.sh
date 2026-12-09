#!/usr/bin/env bash
set -euo pipefail

# build.sh runs this in the source root. A release may be built before it is tagged.
image="${1##*/}"
version='v[0-9]+\.[0-9]+\.[0-9]+(-[0-9A-Za-z]+([.-][0-9A-Za-z]+)*)?'
if [[ "$image" =~ (^|-)($version)\.img$ ]]; then
    printf '%s\n' "${BASH_REMATCH[2]}"
elif revision="$(git rev-parse --short HEAD 2>/dev/null)"; then
    changes="$(git status --porcelain)"
    if [[ -z "$changes" ]]; then
        while IFS= read -r tag; do
            if [[ "$tag" =~ ^$version$ ]]; then
                printf '%s\n' "$tag"
                exit 0
            fi
        done < <(git tag --points-at HEAD --sort=-version:refname)
    fi
    printf 'dev-%s%s\n' "$revision" "${changes:+-dirty}"
else
    printf 'dev\n'
fi
