#!/usr/bin/env bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
TARGET=${TARGET:-aarch64-unknown-linux-gnu}
BIN=${REMAGIC_STORE_BIN:-$ROOT/target/$TARGET/release/remagic-store}
OUT=${OUT_DIR:-$ROOT/dist}
VERSION=$(sed -n 's/^version = "\([^"]*\)"/\1/p' "$ROOT/Cargo.toml" | head -n 1)
BUNDLE=$OUT/remagic-store-$VERSION
ARCHIVE=$BUNDLE.tar.gz

if [ ! -x "$BIN" ] && [ "${REMAGIC_STORE_SKIP_BUILD:-0}" != 1 ]; then
    "$ROOT/scripts/build-remagic.sh"
fi
[ -x "$BIN" ] || { echo "missing ReMagic Store binary: $BIN" >&2; exit 1; }
grep -qx "version = \"$VERSION\"" "$ROOT/manifests/remagic-store.toml"
rm -rf "$BUNDLE" "$ARCHIVE"
mkdir -p "$BUNDLE/payload/bin" "$BUNDLE/payload/share/catalog"
install -m 0644 "$ROOT/manifests/remagic-store.toml" "$BUNDLE/manifest.toml"
install -m 0755 "$BIN" "$BUNDLE/payload/bin/remagic-store"
install -m 0644 "$ROOT/catalog/catalog-v1.json" \
    "$ROOT/catalog/catalog-v1.sig.json" "$ROOT/catalog/trusted-keys.json" \
    "$BUNDLE/payload/share/catalog/"
python3 "$ROOT/scripts/remagic-bundle.py" create "$BUNDLE" \
    --app-id remagic-store --package remagic-store --version "$VERSION"
python3 "$ROOT/scripts/remagic-bundle.py" verify "$BUNDLE" \
    --app-id remagic-store --package remagic-store --version "$VERSION"
tar --sort=name --mtime='@0' --owner=0 --group=0 --numeric-owner \
    -C "$BUNDLE" -cf - bundle.json manifest.toml payload | gzip -n >"$ARCHIVE"
printf '%s\n' "$ARCHIVE"
sha256sum "$ARCHIVE"
