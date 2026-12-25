#!/usr/bin/env bash
# The same gate runs locally and in Jenkins: `bash scripts/ci-check.sh`.
set -euo pipefail
cargo fmt --all -- --check
cargo xtask layers
# JSON for SonarQube, then the blocking human-readable run.
cargo clippy --workspace --all-targets --message-format=json -- -D warnings > clippy-report.json || true
cargo clippy --workspace --all-targets -- -D warnings
# The sandbox tests load the example plugin component.
bash scripts/build-wasm-example.sh
cargo llvm-cov --workspace --lcov --output-path lcov.info
# The generator every new feature starts from must keep producing code that compiles.
bash tools/check-new-feature.sh
echo "ci-check: OK"
