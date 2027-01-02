#!/usr/bin/env bash
#
# Fetches the yt-dlp that ships inside the app bundle.
#
# This is the 3 MB zipapp, not one of the 40 MB standalone builds, and that is
# a measured choice. The PyInstaller onefile build re-extracts itself into a
# fresh temp directory on every run, which the system then rescans: 22 seconds per
# probe, every probe. The onedir build fixes the speed and costs 124 MB
# unpacked. The zipapp needs a python3 on the machine, but when there is one it
# starts in half a second and weighs nothing.
#
# It is only ever the fallback — garia prefers a yt-dlp on PATH, because this
# copy is frozen at the version below and extractors break as sites change.
#
# Usage: scripts/fetch-ytdlp-sidecar.sh
#        (re-running is a no-op)

set -euo pipefail

VERSION="2026.12.12"
# From the release's own SHA2-256SUMS.
SHA256="64dc23fcd1838b1c085d20b4e60c63add7d8847f93348f58f28dc91ddf9a07cf"
URL="https://github.com/yt-dlp/yt-dlp/releases/download/${VERSION}/yt-dlp"

ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
DEST="${ROOT}/src-tauri/resources/yt-dlp"

if [ -f "${DEST}" ]; then
  echo "yt-dlp already present: ${DEST#"${ROOT}/"}"
  exit 0
fi

echo "Fetching yt-dlp ${VERSION} — 3 MB, once."

SOURCE="$("${ROOT}/scripts/download-verified.sh" "${URL}" "${SHA256}" "yt-dlp-${VERSION}")"

# Pure Python, so one copy serves every architecture. Garia never execs it
# directly — a GUI app doesn't inherit the PATH the shebang would need — so it
# is handed to a python3 the backend found for itself.
mkdir -p "${ROOT}/src-tauri/resources"
cp "${SOURCE}" "${DEST}"
echo "Fetched ${DEST#"${ROOT}/"} ($(du -h "${DEST}" | cut -f1))"
