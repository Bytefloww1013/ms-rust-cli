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
  local line
  if command -v sha256sum >/dev/null 2>&1; then
    line="$(sha256sum "$1")" || { echo "sha256sum failed: $1" >&2; exit 2; }
  elif command -v shasum >/dev/null 2>&1; then
    line="$(shasum -a 256 "$1")" || { echo "shasum failed: $1" >&2; exit 2; }
  else
    echo "Neither sha256sum nor shasum is available." >&2
    exit 2
  fi
  printf '%s\n' "${line%% *}"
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
STAGED_TEXT=""
STAGED_HASH=""
trap 'rm -f "$TMP" ${STAGED_TEXT:+"$STAGED_TEXT"} ${STAGED_HASH:+"$STAGED_HASH"}' EXIT

if ! curl --fail --silent --show-error --location \
  --connect-timeout 15 --max-time 60 --output "$TMP" -- "$URL"; then
  echo "Download failed: $URL" >&2
  exit 2
fi

if [[ ! -s "$TMP" ]]; then
  echo "Download was empty: $URL" >&2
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

# Stage both files beside their targets, then rename, so a failed run never
# leaves a half-written vendored file.
STAGED_TEXT="$(mktemp "$TARGET.XXXXXX")"
STAGED_HASH="$(mktemp "$HASH_FILE.XXXXXX")"
cp "$TMP" "$STAGED_TEXT"
printf '%s\n' "$NEW_HASH" > "$STAGED_HASH"
chmod 644 "$STAGED_TEXT" "$STAGED_HASH"
mv -f "$STAGED_TEXT" "$TARGET"
mv -f "$STAGED_HASH" "$HASH_FILE"
echo "Updated guidelines/all.txt ($NEW_HASH)"
