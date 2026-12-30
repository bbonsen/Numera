#!/usr/bin/env bash
# Preflight of the Apple signing and notarization secrets, run on macOS in about a minute,
# before anything is built (.github/workflows/preflight.yml). It checks what made 0.7.1's
# macOS jobs fail late: a certificate that does not open with its password, an identity that is
# not in the certificate or is not a "Developer ID Application" one, an API issuer that is not a
# UUID, and credentials Apple does not accept.
#
# Reads APPLE_CERTIFICATE (base64 .p12), APPLE_CERTIFICATE_PASSWORD, APPLE_SIGNING_IDENTITY and
# either APPLE_API_ISSUER + APPLE_API_KEY + APPLE_API_PRIVATE_KEY or APPLE_ID + APPLE_PASSWORD +
# APPLE_TEAM_ID from the environment. PREFLIGHT_OFFLINE=1 skips asking Apple (for local tests).
#
# It never prints a secret's value or part of one: messages name the secret and what is wrong.
# The one thing shown from the certificate is the kind of each identity in it ("Apple
# Distribution", "Developer ID Application"), which is not secret and says what to fix.
set -uo pipefail

errors=0
err() { # err <secret> <message>
  echo "::error title=$1::$1: $2"
  errors=$((errors + 1))
}
ok() { echo "ok: $*"; }

work=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/preflight-apple.XXXXXX")
keychain="$work/preflight.keychain-db"
cleanup() {
  security delete-keychain "$keychain" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT

# --- certificate and identity
cert_ok=false
team_in_identity=""
if [[ -z "${APPLE_CERTIFICATE:-}" ]]; then
  err APPLE_CERTIFICATE "is not set"
elif ! printf '%s' "$APPLE_CERTIFICATE" | base64 --decode > "$work/cert.p12" 2>/dev/null || [[ ! -s "$work/cert.p12" ]]; then
  err APPLE_CERTIFICATE "is not base64 (it must be the .p12 file encoded with base64)"
else
  kcpw=$(openssl rand -hex 16)
  # create-keychain also adds the keychain to the user's search list; put the list back, since
  # everything below names the keychain itself
  saved=()
  while IFS= read -r k; do k=${k#"${k%%[![:space:]]*}"}; k=${k//\"/}; [[ -n "$k" ]] && saved+=("$k"); done < <(security list-keychains -d user)
  security create-keychain -p "$kcpw" "$keychain" >/dev/null
  security list-keychains -d user -s "${saved[@]}" >/dev/null
  security unlock-keychain -p "$kcpw" "$keychain" >/dev/null
  if [[ -z "${APPLE_CERTIFICATE_PASSWORD:-}" ]]; then
    err APPLE_CERTIFICATE_PASSWORD "is not set"
  elif ! security import "$work/cert.p12" -k "$keychain" -P "$APPLE_CERTIFICATE_PASSWORD" -T /usr/bin/codesign >"$work/import.log" 2>&1; then
    if grep -qi "MAC verification\|passphrase\|password" "$work/import.log"; then
      err APPLE_CERTIFICATE_PASSWORD "does not open APPLE_CERTIFICATE (wrong password)"
    else
      err APPLE_CERTIFICATE "could not be imported as a .p12 certificate with its private key"
    fi
  else
    cert_ok=true
  fi
fi

if $cert_ok; then
  # every code-signing identity in the certificate (also those macOS does not trust here)
  names=$(security find-identity -p codesigning "$keychain" 2>/dev/null | sed -n 's/^ *[0-9]*) [0-9A-F]\{40\} "\(.*\)".*$/\1/p' | sort -u)
  kinds=$(printf '%s\n' "$names" | sed -n 's/^\([^:]*\):.*/\1/p' | sort -u | paste -sd, - | sed 's/,/, /g')
  if [[ -z "$names" ]]; then
    err APPLE_CERTIFICATE "holds no code-signing identity (a certificate without its private key? export both from Keychain Access as .p12)"
  else
    ok "the certificate opens with its password; identities in it: ${kinds:-none}"
    if [[ -z "${APPLE_SIGNING_IDENTITY:-}" ]]; then
      err APPLE_SIGNING_IDENTITY "is not set"
    elif [[ "$APPLE_SIGNING_IDENTITY" != "Developer ID Application:"* ]]; then
      kind=${APPLE_SIGNING_IDENTITY%%:*}
      case "$kind" in
        "Apple Distribution"|"Apple Development"|"Mac Developer"|"3rd Party Mac Developer Application"|"Developer ID Installer"|"iPhone Distribution"|"iPhone Developer")
          err APPLE_SIGNING_IDENTITY "is an \"$kind\" identity; apps outside the App Store need a \"Developer ID Application\" one" ;;
        *)
          err APPLE_SIGNING_IDENTITY "must be the full name of a \"Developer ID Application: <name> (<team id>)\" identity" ;;
      esac
    elif ! grep -qxF -- "$APPLE_SIGNING_IDENTITY" <<<"$names"; then
      if grep -q '^Developer ID Application:' <<<"$names"; then
        err APPLE_SIGNING_IDENTITY "is not the name of the Developer ID Application identity in APPLE_CERTIFICATE (it must match exactly, team id in brackets included)"
      else
        err APPLE_CERTIFICATE "holds no Developer ID Application identity (it has: ${kinds:-none}); export the Developer ID Application certificate"
      fi
    else
      ok "APPLE_SIGNING_IDENTITY is the Developer ID Application identity in the certificate"
      team_in_identity=$(sed -n 's/.*(\([A-Z0-9]\{10\}\))$/\1/p' <<<"$APPLE_SIGNING_IDENTITY")
      # expiry, from the certificate itself
      if pem=$(security find-certificate -c "$APPLE_SIGNING_IDENTITY" -p "$keychain" 2>/dev/null) && [[ -n "$pem" ]]; then
        if ! openssl x509 -noout -checkend 0 <<<"$pem" >/dev/null 2>&1; then
          err APPLE_CERTIFICATE "has expired; make a new Developer ID Application certificate"
        elif ! openssl x509 -noout -checkend $((30 * 86400)) <<<"$pem" >/dev/null 2>&1; then
          echo "::warning title=APPLE_CERTIFICATE::APPLE_CERTIFICATE expires within 30 days"
        else
          ok "the certificate is valid for more than 30 days"
        fi
      fi
    fi
  fi
fi

# --- notarization credentials
uuid_re='^[0-9a-fA-F]{8}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{4}-[0-9a-fA-F]{12}$'
auth=()
if [[ -n "${APPLE_API_ISSUER:-}${APPLE_API_KEY:-}${APPLE_API_PRIVATE_KEY:-}" ]]; then
  good=true
  if [[ -z "${APPLE_API_ISSUER:-}" ]]; then err APPLE_API_ISSUER "is not set"; good=false
  elif ! [[ "$APPLE_API_ISSUER" =~ $uuid_re ]]; then
    err APPLE_API_ISSUER "is not a UUID: it is the Issuer ID shown above the keys in App Store Connect → Users and Access → Integrations (like 69a6de7e-…), not the key id or team id"
    good=false
  fi
  if [[ -z "${APPLE_API_KEY:-}" ]]; then err APPLE_API_KEY "is not set"; good=false
  elif ! [[ "$APPLE_API_KEY" =~ ^[A-Z0-9]{10}$ ]]; then
    err APPLE_API_KEY "is not a key id (10 capital letters and digits, the Key ID column; the AuthKey_<id>.p8 file name has it)"
    good=false
  fi
  key="$work/AuthKey.p8"
  if [[ -z "${APPLE_API_PRIVATE_KEY:-}" ]]; then err APPLE_API_PRIVATE_KEY "is not set"; good=false
  else
    # the workflow takes the .p8 text or its base64
    if grep -q "BEGIN PRIVATE KEY" <<<"$APPLE_API_PRIVATE_KEY"; then
      printf '%s\n' "$APPLE_API_PRIVATE_KEY" > "$key"
    else
      printf '%s' "$APPLE_API_PRIVATE_KEY" | base64 --decode > "$key" 2>/dev/null || : > "$key"
    fi
    if ! grep -q "BEGIN PRIVATE KEY" "$key" || ! openssl pkey -in "$key" -noout >/dev/null 2>&1; then
      err APPLE_API_PRIVATE_KEY "is not the contents of an AuthKey_<id>.p8 file (or its base64)"
      good=false
    elif ! openssl pkey -in "$key" -text -noout 2>/dev/null | grep -q "prime256v1\|P-256"; then
      err APPLE_API_PRIVATE_KEY "is a private key, but not an App Store Connect one (those are P-256 EC keys)"
      good=false
    fi
  fi
  if $good; then
    ok "the App Store Connect API key's issuer, id and private key have the right form"
    auth=(--issuer "$APPLE_API_ISSUER" --key-id "$APPLE_API_KEY" --key "$key")
    what="the App Store Connect API key (APPLE_API_ISSUER, APPLE_API_KEY, APPLE_API_PRIVATE_KEY)"
  fi
elif [[ -n "${APPLE_ID:-}${APPLE_PASSWORD:-}${APPLE_TEAM_ID:-}" ]]; then
  good=true
  if [[ -z "${APPLE_ID:-}" ]]; then err APPLE_ID "is not set"; good=false
  elif ! [[ "$APPLE_ID" =~ ^[^@[:space:]]+@[^@[:space:]]+\.[^@[:space:]]+$ ]]; then err APPLE_ID "is not an e-mail address"; good=false; fi
  if [[ -z "${APPLE_PASSWORD:-}" ]]; then err APPLE_PASSWORD "is not set"; good=false
  elif ! [[ "$APPLE_PASSWORD" =~ ^[a-z]{4}-[a-z]{4}-[a-z]{4}-[a-z]{4}$ ]]; then
    echo "::warning title=APPLE_PASSWORD::APPLE_PASSWORD does not look like an app-specific password (xxxx-xxxx-xxxx-xxxx from account.apple.com); the account password does not work"
  fi
  if [[ -z "${APPLE_TEAM_ID:-}" ]]; then err APPLE_TEAM_ID "is not set"; good=false
  elif ! [[ "$APPLE_TEAM_ID" =~ ^[A-Z0-9]{10}$ ]]; then err APPLE_TEAM_ID "is not a team id (10 capital letters and digits)"; good=false
  elif [[ -n "$team_in_identity" && "$APPLE_TEAM_ID" != "$team_in_identity" ]]; then
    err APPLE_TEAM_ID "is not the team of APPLE_SIGNING_IDENTITY (the id in its brackets)"; good=false
  fi
  if $good; then
    auth=(--apple-id "$APPLE_ID" --password "$APPLE_PASSWORD" --team-id "$APPLE_TEAM_ID")
    what="the Apple ID (APPLE_ID, APPLE_PASSWORD, APPLE_TEAM_ID)"
  fi
else
  echo "::warning::No notarization secrets: the app would be signed but not notarized"
fi

# Apple's answer: `notarytool history` only lists past submissions
if (( ${#auth[@]} )); then
  if [[ "${PREFLIGHT_OFFLINE:-}" == 1 ]]; then
    echo "skipped: asking Apple (PREFLIGHT_OFFLINE=1)"
  elif xcrun notarytool history "${auth[@]}" --output-format json >"$work/history.json" 2>"$work/history.err"; then
    ok "Apple accepts $what"
  else
    # notarytool's message is not printed: it can quote what it was given
    if grep -qi "401\|unauthori\|authenticat\|credentials\|invalid" "$work/history.err"; then
      err NOTARIZATION "Apple does not accept $what: check each value (a revoked key, or a key of another team, also fails here)"
    else
      err NOTARIZATION "asking Apple with $what failed for another reason (network or Apple's service); run the preflight again"
    fi
  fi
fi

if (( errors )); then
  echo "Apple preflight: $errors problem(s); fix the secrets named above (docs/RELEASING.md)."
  exit 1
fi
echo "Apple preflight: everything checked is in order."
