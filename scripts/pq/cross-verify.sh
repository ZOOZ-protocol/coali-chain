#!/usr/bin/env bash
# Cross-check: noble-produced ML-DSA-65 sig (docs/pq/test-vector-*.hex) verifies in fips204.
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
PK=$(tr -d '\n' < "$ROOT/docs/pq/test-vector-pk.hex")
SIG=$(tr -d '\n' < "$ROOT/docs/pq/test-vector-sig.hex")
MSG=$(node -e "console.log(JSON.parse(require('fs').readFileSync('$ROOT/docs/pq/test-vectors.json','utf8')).message)")
SEED=$(node -e "console.log(JSON.parse(require('fs').readFileSync('$ROOT/docs/pq/test-vectors.json','utf8')).seed32)")

cd "$ROOT"
cargo test -p pallet-pq-keys tests::noble_cross_vector_verifies -- --exact --nocapture
echo "cross-verify OK (noble → fips204)"
