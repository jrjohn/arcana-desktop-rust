#!/usr/bin/env bash
# Prove that tools/new-feature.sh still generates code that lints and passes its own tests:
# two features (one two-word name) in a throw-away copy of this tree. Dependencies come from
# the caller's target directory, so only the workspace crates are rebuilt.
set -euo pipefail
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$ROOT/target}"
COPY="$(mktemp -d)"
trap 'rm -rf "${COPY:?}"' EXIT
tar -C "$ROOT" --exclude=./target --exclude=./.git --exclude=./dist --exclude=./smoke-out -cf - . | tar -C "$COPY" -xf -
cd "$COPY"
tools/new-feature.sh Invoice >/dev/null
sleep 1 # migration versions have one-second resolution
tools/new-feature.sh PurchaseOrder >/dev/null
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
P="$(sed -n 's/^name = "\(.*\)-domain"/\1/p' crates/*-domain/Cargo.toml)"
for x in invoice purchase_order; do
    cargo test -p "$P-data" --test "${x}_repository_tests"
    cargo test -p "$P-infra" --test "${x}_service_tests"
done
cargo test -p "$P-ui" --lib -- pages::invoice pages::purchase_order
cargo test -p "$P-data" --lib migrations_create_every_table
echo "check-new-feature: OK"
