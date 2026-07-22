#!/usr/bin/env bash
set -euo pipefail

ROOT=$(CDPATH= cd -- "$(dirname -- "$0")/.." && pwd)
cd "$ROOT"
cargo fmt --all --check
cargo test --workspace --all-targets
cargo clippy --workspace --all-targets -- -D warnings
for script in scripts/*.sh; do
    bash -n "$script"
done
cargo run --quiet -p remagic-store -- verify \
    catalog/catalog-v1.json catalog/catalog-v1.sig.json catalog/trusted-keys.json
cargo run --quiet -p remagic-store -- demo paper_pro >/dev/null
cargo run --quiet -p remagic-store -- demo paper_pro_move >/dev/null
echo "ReMagic Store checks passed"
