#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."
engine=2f94d4c6e1c350e2057656fabeb23a0d5697e671
if ! git cat-file -e "$engine^{commit}" 2>/dev/null; then
  git fetch --no-tags origin "$engine"
fi

# Keep the old CLI, dependency graph and native builds entirely separate.
export CARGO_TARGET_DIR="$PWD/target-wasm"
src="$CARGO_TARGET_DIR/engine-v1"
mkdir -p "$src"
if [[ ! -f "$src/.revision" ]]; then
  git archive "$engine" Cargo.toml Cargo.lock compute domain-types file-io infra | tar -x -C "$src"
  echo "$engine" > "$src/.revision"
elif [[ "$(cat "$src/.revision")" != "$engine" ]]; then
  echo "Move $src aside to build the new engine revision." >&2
  exit 1
fi

# Use the same bindgen version check and trap-recovery hook as the original UI.
bash compute/wasm/build.sh --profile "${MOG_WASM_PROFILE:-dev}" --engine-v1
echo "Built browser module from $engine"
