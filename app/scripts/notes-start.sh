#!/bin/sh
# notes-start.sh <tag>: the app tag that the release notes of <tag> start from, nothing before the first release.
# A version sorts after its pre-releases (versionsort.suffix). A pre-release's notes start at the tag just below
# it; a final version's at the final version before it, so they list everything since that release.
set -eu
tag=$1
tags=$(git -c versionsort.suffix=- tag --list 'app-v*' --sort=v:refname)
case "${tag#app-v}" in
  *-*) ;;
  *) tags=$(printf '%s\n' "$tags" | grep -v '^app-v[^-]*-' || true) ;;
esac
printf '%s\n' "$tags" | grep -B1 -xF "$tag" | grep -vxF "$tag" || true
