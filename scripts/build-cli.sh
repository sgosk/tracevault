#!/usr/bin/env bash
# Build the tracevault CLI for linux/amd64 inside docker and drop the binary
# at <repo>/tracevault-bin. Reused by the docker wrapper in scripts/tracevault.
set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd -P)"
cd "$REPO_ROOT"

docker run --rm \
  -v "$REPO_ROOT:/app" \
  -v "tracevault-cli-cargo-cache:/usr/local/cargo/registry" \
  -v "tracevault-cli-target:/app/target" \
  -w /app \
  rust:1.88-slim \
  bash -c '
    set -euo pipefail
    apt-get update -qq
    apt-get install -y -qq pkg-config libssl-dev cmake >/dev/null
    # The enterprise crate is optional. Stub it so cargo can resolve the path
    # dependency without pulling in the real (closed-source) tree.
    mkdir -p enterprise/src
    printf "%s\n" \
      "[package]" \
      "name = \"tracevault-enterprise\"" \
      "version = \"0.1.0\"" \
      "edition = \"2021\"" \
      "" \
      "[dependencies]" \
      "tracevault-core = { path = \"../crates/tracevault-core\" }" \
      > enterprise/Cargo.toml
    : > enterprise/src/lib.rs
    cargo build --release -p tracevault-cli
    cp target/release/tracevault /app/tracevault-bin
  '

echo "Built: $REPO_ROOT/tracevault-bin"
