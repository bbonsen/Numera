#!/usr/bin/env bash
# Authenticode-signs the given files on a Windows runner (Git Bash), with whichever is set up:
#   a PFX certificate:     WINDOWS_CERTIFICATE (base64 .pfx), WINDOWS_CERTIFICATE_PASSWORD
#   Azure Trusted Signing: AZURE_CLIENT_ID, AZURE_CLIENT_SECRET, AZURE_TENANT_ID,
#                          AZURE_SIGNING_ENDPOINT, AZURE_SIGNING_ACCOUNT, AZURE_SIGNING_PROFILE
#                          (needs `trusted-signing-cli` on PATH)
# Prints nothing and exits 0 when neither is configured, so unsigned builds keep working.
set -euo pipefail

timestamp_url="${WINDOWS_TIMESTAMP_URL:-http://timestamp.digicert.com}"

signtool_path() {
  ls -d "/c/Program Files (x86)/Windows Kits/10/bin/"*/x64/signtool.exe 2>/dev/null | sort -V | tail -1
}

if [[ -n "${WINDOWS_CERTIFICATE:-}" && -n "${WINDOWS_CERTIFICATE_PASSWORD:-}" ]]; then
  signtool=$(signtool_path)
  [[ -n "$signtool" ]] || { echo "::error::signtool.exe not found"; exit 1; }
  pfx="$RUNNER_TEMP/numera-signing.pfx"
  echo "$WINDOWS_CERTIFICATE" | base64 --decode > "$pfx"
  trap 'rm -f "$pfx"' EXIT
  for f in "$@"; do
    "$signtool" sign /f "$(cygpath -w "$pfx")" /p "$WINDOWS_CERTIFICATE_PASSWORD" \
      /fd sha256 /tr "$timestamp_url" /td sha256 /d Numera "$(cygpath -w "$f")"
    echo "Signed (PFX): $(basename "$f")"
  done
elif [[ -n "${AZURE_CLIENT_ID:-}" && -n "${AZURE_SIGNING_ACCOUNT:-}" ]]; then
  for f in "$@"; do
    trusted-signing-cli -e "$AZURE_SIGNING_ENDPOINT" -a "$AZURE_SIGNING_ACCOUNT" \
      -c "$AZURE_SIGNING_PROFILE" -d Numera "$(cygpath -w "$f")"
    echo "Signed (Azure Trusted Signing): $(basename "$f")"
  done
fi
