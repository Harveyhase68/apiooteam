#!/usr/bin/env bash
set -euo pipefail

VERSION="${1:-0.1.0}"
BINARY_PATH="${2:-target/release/apioteam}"
OUTPUT_DIR="${3:-dist-portable}"

if [ ! -f "$BINARY_PATH" ]; then
  echo "Error: Release binary not found at '$BINARY_PATH'. Run 'pnpm tauri build --no-bundle' first." >&2
  exit 1
fi

STAGE_NAME="ApiOTeam-${VERSION}-linux-x64-portable"
STAGE_DIR="${OUTPUT_DIR}/${STAGE_NAME}"
rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR"

cp "$BINARY_PATH" "${STAGE_DIR}/apioteam"
chmod +x "${STAGE_DIR}/apioteam"
cp LICENSE "${STAGE_DIR}/LICENSE"
cp README.md "${STAGE_DIR}/README.md"
printf 'Portable mode enabled: ApiOTeam stores its SQLite database inside ./data/ next to the executable.\n' > "${STAGE_DIR}/apioteam.portable"

ARCHIVE_PATH="${OUTPUT_DIR}/${STAGE_NAME}.tar.gz"
tar -C "$OUTPUT_DIR" -czf "$ARCHIVE_PATH" "$STAGE_NAME"

sha256sum "$ARCHIVE_PATH"
