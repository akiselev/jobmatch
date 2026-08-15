#!/usr/bin/env bash
set -euo pipefail

cargo fmt --all -- --check
cargo check --all-targets
cargo test --no-default-features
cargo test

# Optional, expensive build path:
# cargo check --all-targets --features qwen3
