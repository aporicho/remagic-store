#!/usr/bin/env bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
CATALOG=${CATALOG:-$ROOT/catalog/catalog-v1.json}
TRUSTED_KEYS=${TRUSTED_KEYS:-$ROOT/catalog/trusted-keys.json}
OUTPUT=${OUTPUT:-$ROOT/catalog/catalog-v1.sig.json}
KEY=${REMAGIC_STORE_SIGNING_KEY:?set REMAGIC_STORE_SIGNING_KEY to the offline Ed25519 PEM}
KEY_ID=${REMAGIC_STORE_KEY_ID:-remagic-store-2026-01}
TMP=$(mktemp -d "${TMPDIR:-/tmp}/remagic-store-sign.XXXXXX")
trap 'rm -rf "$TMP"' EXIT

[ -f "$CATALOG" ] && [ -f "$TRUSTED_KEYS" ] && [ -f "$KEY" ] || {
    echo "catalog, trust store, or signing key is missing" >&2
    exit 1
}
[ "$(stat -c %a "$KEY" 2>/dev/null || stat -f %Lp "$KEY")" = 600 ] || {
    echo "signing key must have mode 0600" >&2
    exit 1
}
openssl pkey -in "$KEY" -pubout -outform DER -out "$TMP/public.der"
public=$(tail -c 32 "$TMP/public.der" | openssl base64 -A)
trusted=$(python3 - "$TRUSTED_KEYS" "$KEY_ID" <<'PY'
import json, sys
document = json.load(open(sys.argv[1], encoding="utf-8"))
for key in document["keys"]:
    if key["key_id"] == sys.argv[2]:
        print(key["public_key"])
        break
PY
)
[ "$public" = "$trusted" ] || {
    echo "private key does not match trusted key $KEY_ID" >&2
    exit 1
}
openssl pkeyutl -sign -rawin -inkey "$KEY" -in "$CATALOG" -out "$TMP/signature"
signature=$(openssl base64 -A -in "$TMP/signature")
digest=$(openssl dgst -sha256 -r "$CATALOG" | awk '{print $1}')
temporary=$OUTPUT.tmp.$$
{
    printf '{\n'
    printf '  "schema": 1,\n'
    printf '  "key_id": "%s",\n' "$KEY_ID"
    printf '  "algorithm": "ed25519",\n'
    printf '  "catalog_sha256": "%s",\n' "$digest"
    printf '  "signature": "%s"\n' "$signature"
    printf '}\n'
} >"$temporary"
chmod 0644 "$temporary"
mv "$temporary" "$OUTPUT"
echo "signed catalog with $KEY_ID ($digest)"
