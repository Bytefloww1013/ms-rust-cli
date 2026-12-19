#!/usr/bin/env bash
# Single verify entrypoint. Usage: scripts/verify.sh [--fast]
set -euo pipefail
if [[ "${1:-}" == "-h" || "${1:-}" == "--help" ]]; then
  echo "Usage: scripts/verify.sh [--fast]  (--fast skips tests; used by pre-commit hooks)"
  exit 0
fi
cd "$(dirname "$0")/.."
FAST=0
[[ "${1:-}" == "--fast" ]] && FAST=1
step() { local name=$1; shift; printf '==> %s\n' "$name"; "$@"; }

for check in scripts/verify/*.py; do
  [[ -e "$check" ]] || continue
  step "$(basename "$check")" python3 "$check"
done
step "format" bash -c "cargo fmt --check"
step "lint" bash -c "cargo clippy --locked -- -D warnings"
if [[ $FAST == 0 ]]; then step "test" bash -c "cargo test --locked"; fi
echo "verify: all steps passed"
