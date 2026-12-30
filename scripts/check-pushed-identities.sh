#!/usr/bin/env bash
# Checks the commits of a push to main for personal identifiers: each commit's author and committer
# (name and email) and the lines it adds. The patterns come from the PERSONAL_PATTERNS secret, one fixed
# string per line, so they are never published; without it the check says so and passes.
#
#   PERSONAL_PATTERNS=... bash scripts/check-pushed-identities.sh <before> <after>
set -euo pipefail

before="${1:?the commit before the push}"
after="${2:?the commit the push ends at}"
patterns="$(printf '%s\n' "${PERSONAL_PATTERNS:-}" | grep -v '^[[:space:]]*#' | grep -v '^[[:space:]]*$' || true)"
if [[ -z "$patterns" ]]; then
  echo "identities: no PERSONAL_PATTERNS secret, so nothing is checked." >&2
  exit 0
fi
# A new branch or a forced push has no usable "before": check the last commit only.
if [[ "$before" =~ ^0+$ ]] || ! git cat-file -e "$before^{commit}" 2>/dev/null; then
  range="$after^!"
else
  range="$before..$after"
fi
fail=0
while read -r sha; do
  who="$(git log -1 --format='%an <%ae>%n%cn <%ce>' "$sha")"
  added="$(git show --no-color --format= -U0 "$sha" | grep '^+' | grep -v '^+++' || true)"
  for what in "$who" "$added"; do
    [[ -z "$what" ]] && continue
    if grep -q -i -F -f <(printf '%s\n' "$patterns") <<<"$what"; then
      # Never print what matched: the log is public.
      echo "identities: commit $sha carries a personal identifier in its author, committer or added lines." >&2
      fail=1
    fi
  done
done < <(git rev-list "$range")
exit "$fail"
