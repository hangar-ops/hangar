#!/usr/bin/env bash
# Tests for scripts/check-pushed-identities.sh in a scratch repository.
#
#   bash scripts/check-pushed-identities-test.sh
set -euo pipefail

here="$(cd "$(dirname "$0")/.." && pwd)"
work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT
failures=0
git init -q "$work/r"
cd "$work/r"
commit() {
  GIT_AUTHOR_NAME="$1" GIT_AUTHOR_EMAIL="$2" GIT_COMMITTER_NAME="$1" GIT_COMMITTER_EMAIL="$2" \
    git -c commit.gpgsign=false commit -q --allow-empty -m "$3"
  git rev-parse HEAD
}
check() {
  PERSONAL_PATTERNS="$1" bash "$here/scripts/check-pushed-identities.sh" "$2" "$3" >/dev/null 2>&1 && got=ok || got=fail
  if [ "$got" = "$4" ]; then echo "ok   $5"; else echo "FAIL $5: expected $4, got $got"; failures=$((failures + 1)); fi
}
base="$(commit "Sam" "1+sam@users.noreply.github.com" base)"
clean="$(commit "Sam" "1+sam@users.noreply.github.com" clean)"
personal="$(commit "Someone Private" "someone@mail.example" personal)"
check "" "$base" "$personal" ok "no secret: nothing is checked"
check "someone private" "$base" "$clean" ok "a clean push passes"
check "someone private" "$base" "$personal" fail "a personal author in the push is refused"
check "someone private" "0000000000000000000000000000000000000000" "$personal" fail "a new branch checks its last commit"
echo "$failures failed"
[ "$failures" = 0 ]
