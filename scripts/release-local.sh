#!/usr/bin/env bash
# Builds the macOS release of a tag on this Mac and attaches it to the tag's GitHub release:
# the desktop app (.dmg) and the command-line tool (.tar.gz) for every macOS target whose Rust
# standard library is installed, copies under names without the version (for
# releases/latest/download/<name>), and SHA256SUMS.txt.
#
#   scripts/release-local.sh v0.3.0            build and upload
#   scripts/release-local.sh v0.3.0 --dry-run  build only; prints what it would upload
#
# The tag must exist on GitHub (git tag -a v0.3.0 -m "Numera 0.3.0" && git push origin v0.3.0).
# The release is created as a draft if it does not exist yet (a pre-release when the tag has
# a "-"); this script never publishes it, because published releases are immutable here. The
# Release workflow publishes the draft once every platform is in it.
# A pushed tag also starts the Release workflow, which builds every platform; run this script
# when the macOS part should come from this Mac instead (see docs/RELEASING.md).
#
# Signing: with APPLE_SIGNING_IDENTITY set (and, for notarization, APPLE_ID, APPLE_PASSWORD
# and APPLE_TEAM_ID, or APPLE_API_ISSUER, APPLE_API_KEY and APPLE_API_KEY_PATH), Tauri signs
# and notarizes the app and this script signs the CLI. Without them both are ad-hoc signed.
set -euo pipefail

TAG="${1:-}"; DRY=false
[[ "${2:-}" == --dry-run ]] && DRY=true
[[ "$TAG" == v* ]] || { echo "usage: $0 <tag, e.g. v0.3.0> [--dry-run]" >&2; exit 2; }
VERSION="${TAG#v}"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

[[ "$(uname -s)" == Darwin ]] || { echo "This script builds the macOS release and runs on a Mac." >&2; exit 1; }
command -v gh >/dev/null || { echo "Needs the GitHub CLI (gh)." >&2; exit 1; }
command -v npm >/dev/null || { echo "Needs Node.js (npm)." >&2; exit 1; }

git fetch -q --tags origin
git rev-parse -q --verify "refs/tags/$TAG" >/dev/null || { echo "No tag $TAG (push it first)." >&2; exit 1; }
git ls-remote --exit-code --tags origin "refs/tags/$TAG" >/dev/null || { echo "Tag $TAG is not on GitHub yet: git push origin $TAG" >&2; exit 1; }
COMMIT="$(git rev-parse "$TAG^{commit}")"
grep -q "^version = \"$VERSION\"" Cargo.toml || [[ "$VERSION" == *-* ]] || echo "warning: Cargo.toml's version is not $VERSION" >&2

# Which macOS targets can be built here.
SYSROOT="$(rustc --print sysroot)"
TARGETS=()
for t in aarch64-apple-darwin x86_64-apple-darwin; do
  if [[ -d "$SYSROOT/lib/rustlib/$t/lib" ]]; then TARGETS+=("$t")
  else echo "skipping $t: its Rust standard library is not installed (rustup target add $t)" >&2; fi
done
(( ${#TARGETS[@]} )) || { echo "No macOS target to build." >&2; exit 1; }

# Build from a clean export of the tag, never from the working tree.
WORK="$(mktemp -d "${TMPDIR:-/tmp}/numera-release.XXXXXX")"
SRC="$WORK/src"; OUT="$WORK/out"; mkdir -p "$SRC" "$OUT"
echo "Building $TAG ($COMMIT) in $WORK"
git archive "$COMMIT" | tar -x -C "$SRC"
if [[ -d "$ROOT/node_modules" ]]; then cp -R "$ROOT/node_modules" "$SRC/"; else (cd "$SRC" && npm ci); fi
export CARGO_TARGET_DIR="$ROOT/target/release-local"

SIGN_ID="${APPLE_SIGNING_IDENTITY:--}"
for t in "${TARGETS[@]}"; do
  arch=${t%%-*}; [[ "$arch" == x86_64 ]] && dmgarch=x64 || dmgarch=$arch

  echo "== CLI $t"
  (cd "$SRC" && cargo build --release --locked -p numera-cli --target "$t")
  exe="$CARGO_TARGET_DIR/$t/release/numera"
  if [[ "$SIGN_ID" == - ]]; then codesign --force -s - "$exe"
  else codesign --force --options runtime --timestamp --entitlements "$ROOT/crates/numera-app/Entitlements.plist" -s "$SIGN_ID" "$exe"; fi
  name="numera-$VERSION-$t"
  mkdir "$WORK/$name"
  cp "$exe" "$SRC/LICENSE" "$SRC/NOTICE" "$SRC/README.md" "$SRC/NOTES.md" "$WORK/$name/"
  cp -R "$SRC/examples" "$WORK/$name/"
  tar -C "$WORK" -czf "$OUT/$name.tar.gz" "$name"
  cp "$OUT/$name.tar.gz" "$OUT/numera-cli-$t.tar.gz"

  echo "== App $t"
  (cd "$SRC" && npm run build -- --target "$t" --bundles app,dmg \
      --config "{\"bundle\":{\"macOS\":{\"signingIdentity\":\"$SIGN_ID\"}}}")
  dmg=$(ls "$CARGO_TARGET_DIR/$t/release/bundle/dmg/"*.dmg | head -1)
  cp "$dmg" "$OUT/Numera_${VERSION}_${dmgarch}.dmg"
  cp "$dmg" "$OUT/numera-macos-$arch.dmg"
done

# Checks: the app is signed (ad-hoc or Developer ID) and the CLI runs.
for t in "${TARGETS[@]}"; do
  codesign --verify --deep --strict "$CARGO_TARGET_DIR/$t/release/bundle/macos/Numera.app"
  [[ "$t" == "$(uname -m | sed 's/arm64/aarch64/')-apple-darwin" ]] && "$CARGO_TARGET_DIR/$t/release/numera" --version
done

# Checksums: keep the lines of assets this script does not build (Windows, Linux).
(cd "$OUT" && shasum -a 256 -- * > "$WORK/mine.txt")
if gh release view "$TAG" >/dev/null 2>&1 && gh release download "$TAG" -p SHA256SUMS.txt -D "$WORK/old" >/dev/null 2>&1; then
  awk 'NR==FNR { mine[$2]=1; next } !($2 in mine)' "$WORK/mine.txt" "$WORK/old/SHA256SUMS.txt" > "$WORK/keep.txt"
else
  : > "$WORK/keep.txt"
fi
sort -k2 "$WORK/keep.txt" "$WORK/mine.txt" > "$OUT/SHA256SUMS.txt"

echo; echo "Built in $OUT:"; ls -la "$OUT"
if $DRY; then echo "Dry run: nothing uploaded."; exit 0; fi

if draft=$(gh release view "$TAG" --json isDraft -q .isDraft 2>/dev/null); then
  [[ "$draft" == true ]] || { echo "Release $TAG is already published and cannot change: tag a new version." >&2; exit 1; }
else
  pre=(); [[ "$TAG" == *-* ]] && pre=(--prerelease)
  notes=(--generate-notes); [[ -f "docs/release-notes/$TAG.md" ]] && notes=(--notes-file "docs/release-notes/$TAG.md")
  gh release create "$TAG" --draft --verify-tag --title "Numera $VERSION" "${notes[@]}" "${pre[@]}"
fi
gh release upload "$TAG" "$OUT"/* --clobber
echo "Uploaded to $(gh release view "$TAG" --json url -q .url)"
echo "The release is a draft: run the Release workflow for $TAG (windows-linux) to add the rest; it publishes the draft when every platform is in."
