#!/usr/bin/env bash
# Blocks commits whose staged changes contain personal identifiers.
#
# The patterns live OUTSIDE the repo so they are never published:
#   ${HANGAR_PERSONAL_PATTERNS:-$HOME/.config/hangar/personal-patterns.txt}
# One fixed string per line (case-insensitive). Lines starting with # are ignored.
# Checked against the added lines, the staged paths and the commit's author and committer names and
# emails. Where the patterns file exists (the owner's machine), the author and committer emails must
# also be GitHub noreply or bot addresses: a personal address is published with every commit.
set -euo pipefail

patterns_file="${HANGAR_PERSONAL_PATTERNS:-$HOME/.config/hangar/personal-patterns.txt}"

if [[ ! -f "$patterns_file" ]]; then
  echo "personal-info: no patterns file at $patterns_file, skipping." >&2
  exit 0
fi

patterns="$(grep -v '^[[:space:]]*#' "$patterns_file" | grep -v '^[[:space:]]*$' || true)"
[[ -z "$patterns" ]] && exit 0

fail=0

# The author this commit would carry (the name and email git records in history), and the
# paths it changes: both are published too.
author="$(git var GIT_AUTHOR_IDENT 2>/dev/null || true)"
committer="$(git var GIT_COMMITTER_IDENT 2>/dev/null || true)"
paths="$(git diff --cached --name-only --diff-filter=ACMR || true)"
for ident in "$author" "$committer"; do
  email="$(printf '%s\n' "$ident" | sed -n 's/.*<\(.*\)>.*/\1/p')"
  case "$email" in
    *@users.noreply.github.com | noreply@github.com) ;;
    *)
      echo "personal-info: the commit would be published as <$email>, not a GitHub noreply address." >&2
      echo "Commit with git -c user.email=<id>+<login>@users.noreply.github.com, or set it for this repository." >&2
      fail=1
      ;;
  esac
done
for what in "$author" "$committer" "$paths"; do
  [[ -z "$what" ]] && continue
  hits="$(printf '%s\n' "$what" | grep -i -F -f <(printf '%s\n' "$patterns") || true)"
  if [[ -n "$hits" ]]; then
    echo "personal-info: the commit's author or a staged path contains personal identifiers:" >&2
    printf '%s\n' "$hits" | head -20 >&2
    echo "Set a noreply author (git config user.name / user.email) and rename the path." >&2
    fail=1
  fi
done

# Only inspect lines being added in this commit.
added="$(git diff --cached --no-color -U0 --diff-filter=ACMR | grep '^+' | grep -v '^+++' || true)"
if [[ -n "$added" ]]; then
  hits="$(printf '%s\n' "$added" | grep -i -F -f <(printf '%s\n' "$patterns") || true)"
  if [[ -n "$hits" ]]; then
    echo "personal-info: staged changes contain personal identifiers:" >&2
    printf '%s\n' "$hits" | head -20 >&2
    echo "Move these values to local config. They must not be committed." >&2
    fail=1
  fi
fi
exit "$fail"
