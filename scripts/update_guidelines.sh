#!/usr/bin/env bash
# Refresh or check the vendored copy of Microsoft's Rust guidelines.
set -euo pipefail

URL="${MSRUST_GUIDELINES_URL:-https://microsoft.github.io/rust-guidelines/agents/all.txt}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
TARGET="$ROOT/guidelines/all.txt"
HASH_FILE="$ROOT/guidelines/all.txt.sha256"

usage() {
  cat <<'EOF'
Usage: scripts/update_guidelines.sh [--check]

Download Microsoft's combined Rust guidelines file and refresh
guidelines/all.txt and guidelines/all.txt.sha256. With --check, compare the
vendored file against upstream without changing any file: exit 0 on a match,
1 on drift, and 2 on download or usage failure.
EOF
}

sha256() {
  if command -v sha256sum >/dev/null 2>&1; then
    sha256sum "$1" | awk '{print $1}'
  elif command -v shasum >/dev/null 2>&1; then
    shasum -a 256 "$1" | awk '{print $1}'
  else
    echo "Neither sha256sum nor shasum is available." >&2
    exit 2
  fi
}

MODE=update
if [[ $# -gt 1 ]]; then
  usage >&2
  exit 2
fi
case "${1:-}" in
  "") ;;
  --check) MODE=check ;;
  -h|--help) usage; exit 0 ;;
  *) usage >&2; exit 2 ;;
esac

TMP="$(mktemp)"
trap 'rm -f "$TMP"' EXIT

if ! curl --fail --silent --show-error --location \
  --connect-timeout 15 --max-time 60 --output "$TMP" "$URL"; then
  echo "Download failed: $URL" >&2
  exit 2
fi

NEW_HASH="$(sha256 "$TMP")"

if [[ "$MODE" == "check" ]]; then
  if [[ ! -f "$TARGET" ]]; then
    echo "vendored: (missing)"
    echo "upstream: $NEW_HASH"
    exit 1
  fi
  CURRENT_HASH="$(sha256 "$TARGET")"
  echo "vendored: $CURRENT_HASH"
  echo "upstream: $NEW_HASH"
  [[ "$CURRENT_HASH" == "$NEW_HASH" ]] && exit 0
  exit 1
fi

cp "$TMP" "$TARGET"
printf '%s\n' "$NEW_HASH" > "$HASH_FILE"
echo "Updated guidelines/all.txt ($NEW_HASH)"
