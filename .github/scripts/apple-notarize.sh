#!/usr/bin/env bash
# Submits one file (a .zip, .dmg or .pkg) to Apple's notary service, waits for the verdict and
# fails unless it is "Accepted". Stapling is left to the caller (a bare binary cannot be stapled).
#
# Credentials come from the environment, whichever set is complete:
#   App Store Connect API key: APPLE_API_ISSUER, APPLE_API_KEY (key id), APPLE_API_KEY_PATH (.p8)
#   Apple ID:                  APPLE_ID, APPLE_PASSWORD (app-specific password), APPLE_TEAM_ID
set -euo pipefail

file="$1"
if [[ -n "${APPLE_API_ISSUER:-}" && -n "${APPLE_API_KEY:-}" && -n "${APPLE_API_KEY_PATH:-}" ]]; then
  auth=(--issuer "$APPLE_API_ISSUER" --key-id "$APPLE_API_KEY" --key "$APPLE_API_KEY_PATH")
elif [[ -n "${APPLE_ID:-}" && -n "${APPLE_PASSWORD:-}" && -n "${APPLE_TEAM_ID:-}" ]]; then
  auth=(--apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID")
else
  echo "::error::No complete set of notarization credentials" >&2
  exit 1
fi

echo "Notarizing $(basename "$file") ..."
out=$(xcrun notarytool submit "$file" "${auth[@]}" --wait --timeout 30m --output-format json)
echo "$out"
id=$(python3 -c 'import json,sys; print(json.loads(sys.argv[1]).get("id",""))' "$out")
status=$(python3 -c 'import json,sys; print(json.loads(sys.argv[1]).get("status",""))' "$out")
if [[ "$status" != "Accepted" ]]; then
  echo "::error::Notarization of $(basename "$file") ended as '$status'"
  [[ -n "$id" ]] && xcrun notarytool log "$id" "${auth[@]}" || true
  exit 1
fi
echo "Notarized: $(basename "$file")"
