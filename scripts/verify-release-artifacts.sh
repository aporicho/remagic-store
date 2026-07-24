#!/usr/bin/env bash
set -euo pipefail

ROOT=$(CDPATH='' cd -- "$(dirname -- "$0")/.." && pwd)
CATALOG=${1:-$ROOT/catalog/catalog-v1.json}
TMP=$(mktemp -d "${TMPDIR:-/tmp}/remagic-store-artifacts.XXXXXX")
trap 'rm -rf "$TMP"' EXIT

python3 - "$CATALOG" "$TMP/urls.tsv" <<'PY'
import json, sys
doc = json.load(open(sys.argv[1], encoding="utf-8"))
with open(sys.argv[2], "w", encoding="utf-8") as output:
    for app in doc["applications"]:
        for artifact in app["artifacts"]:
            print(
                app["id"], app["package"], app["version"],
                app["required_remagic_api"], artifact["url"],
                artifact["size_bytes"], artifact["sha256"],
                sep="\t", file=output,
            )
PY

while IFS=$'\t' read -r app package version required_api url size expected; do
    [ -n "$app" ] || continue
    case "$url" in
        https://github.com/aporicho/*/releases/download/*) ;;
        *) echo "unsafe artifact URL for $app: $url" >&2; exit 1 ;;
    esac
    archive=$TMP/$app.tar.gz
    echo "verifying $app artifact" >&2
    curl --fail --location --silent --show-error --retry 3 --proto '=https' --tlsv1.2 \
        --output "$archive" "$url"
    actual_size=$(stat -c %s "$archive" 2>/dev/null || stat -f %z "$archive")
    [ "$actual_size" = "$size" ] || { echo "$app size mismatch" >&2; exit 1; }
    actual_sha=$(sha256sum "$archive" | awk '{print $1}')
    [ "$actual_sha" = "$expected" ] || { echo "$app SHA-256 mismatch" >&2; exit 1; }
    bundle=$TMP/$app.bundle.json
    manifest=$TMP/$app.manifest.toml
    tar -xOzf "$archive" bundle.json >"$bundle"
    tar -xOzf "$archive" manifest.toml >"$manifest"
    python3 - "$bundle" "$manifest" "$app" "$package" "$version" "$required_api" <<'PY'
import json, sys, tomllib

bundle = json.load(open(sys.argv[1], encoding="utf-8"))
with open(sys.argv[2], "rb") as source:
    manifest = tomllib.load(source)
expected = {
    "app_id": sys.argv[3],
    "package": sys.argv[4],
    "version": sys.argv[5],
}
for field, value in expected.items():
    if bundle.get(field) != value:
        raise SystemExit(f"bundle {field} mismatch: {bundle.get(field)!r} != {value!r}")
manifest_expected = {
    "id": sys.argv[3],
    "package": sys.argv[4],
    "version": sys.argv[5],
    "required_remagic_api": int(sys.argv[6]),
}
for field, value in manifest_expected.items():
    if manifest.get(field) != value:
        raise SystemExit(f"manifest {field} mismatch: {manifest.get(field)!r} != {value!r}")
PY
done <"$TMP/urls.tsv"
echo "all Store artifacts are published and match the signed catalog"
