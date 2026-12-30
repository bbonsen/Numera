#!/usr/bin/env bash
# Preflight of the GPG secrets that sign SHA256SUMS.txt (.github/workflows/preflight.yml): the
# key imports, holds a secret key that has not expired, and signs a test text with
# GPG_PASSPHRASE, and the signature verifies. 0.7.1's Checksums job failed on a missing and then
# a wrong passphrase, after every platform had built.
#
# Reads GPG_PRIVATE_KEY (armored, or its base64) and GPG_PASSPHRASE (empty for a key without
# one). Works in a GNUPGHOME of its own, removed afterwards. Never prints a secret's value.
set -uo pipefail

errors=0
err() { echo "::error title=$1::$1: $2"; errors=$((errors + 1)); }
ok() { echo "ok: $*"; }

export GNUPGHOME
GNUPGHOME=$(mktemp -d "${RUNNER_TEMP:-${TMPDIR:-/tmp}}/preflight-gpg.XXXXXX")
chmod 700 "$GNUPGHOME"
trap 'gpgconf --kill gpg-agent >/dev/null 2>&1; rm -rf "$GNUPGHOME"' EXIT

if [[ -z "${GPG_PRIVATE_KEY:-}" ]]; then
  err GPG_PRIVATE_KEY "is not set"
else
  if grep -q "BEGIN PGP PUBLIC KEY BLOCK" <<<"$GPG_PRIVATE_KEY"; then
    printf '%s\n' "$GPG_PRIVATE_KEY" > "$GNUPGHOME/key.asc"
  elif grep -q "BEGIN PGP PRIVATE KEY BLOCK" <<<"$GPG_PRIVATE_KEY"; then
    printf '%s\n' "$GPG_PRIVATE_KEY" > "$GNUPGHOME/key.asc"
  else
    printf '%s' "$GPG_PRIVATE_KEY" | base64 --decode > "$GNUPGHOME/key.asc" 2>/dev/null || : > "$GNUPGHOME/key.asc"
  fi
  if grep -q "BEGIN PGP PUBLIC KEY BLOCK" "$GNUPGHOME/key.asc"; then
    err GPG_PRIVATE_KEY "is a public key; export the private one (gpg --armor --export-secret-keys <id>)"
  elif ! gpg --batch --import "$GNUPGHOME/key.asc" >/dev/null 2>&1; then
    err GPG_PRIVATE_KEY "is not an OpenPGP private key, armored or as base64"
  else
    rm -f "$GNUPGHOME/key.asc"
    sec=$(gpg --batch --with-colons --list-secret-keys 2>/dev/null)
    if ! grep -q '^sec' <<<"$sec"; then
      err GPG_PRIVATE_KEY "holds no secret key"
    elif grep -q '^sec:[er]:' <<<"$sec"; then
      err GPG_PRIVATE_KEY "has expired or been revoked; extend it (gpg --quick-set-expire) or make a new one"
    else
      echo "preflight $(date -u +%FT%TZ)" > "$GNUPGHOME/test.txt"
      if gpg --batch --yes --pinentry-mode loopback --passphrase "${GPG_PASSPHRASE:-}" \
           --armor --detach-sign --output "$GNUPGHOME/test.txt.asc" "$GNUPGHOME/test.txt" >/dev/null 2>&1 \
         && gpg --batch --verify "$GNUPGHOME/test.txt.asc" "$GNUPGHOME/test.txt" >/dev/null 2>&1; then
        ok "GPG_PRIVATE_KEY signs with GPG_PASSPHRASE, and the signature verifies"
        exp=$(awk -F: '/^sec/ {print $7; exit}' <<<"$sec")
        if [[ -n "$exp" ]] && (( exp - $(date +%s) < 30 * 86400 )); then
          echo "::warning title=GPG_PRIVATE_KEY::GPG_PRIVATE_KEY expires within 30 days"
        fi
      elif [[ -z "${GPG_PASSPHRASE:-}" ]]; then
        err GPG_PASSPHRASE "is not set, and GPG_PRIVATE_KEY needs a passphrase"
      else
        err GPG_PASSPHRASE "does not unlock GPG_PRIVATE_KEY (wrong passphrase)"
      fi
    fi
  fi
fi

if (( errors )); then
  echo "GPG preflight: $errors problem(s); fix the secrets named above (docs/RELEASING.md)."
  exit 1
fi
echo "GPG preflight: everything checked is in order."
