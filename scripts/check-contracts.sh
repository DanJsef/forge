#!/bin/sh
# Regenerates the shared TypeScript types and fails when they differ from the ones in Git.
set -eu

cd "$(dirname -- "$0")/.."
npm run --silent generate:contracts
git diff --exit-code -- src/generated || {
  echo "src/generated did not match the Rust types and is now regenerated." >&2
  echo "To update it: run \`npm run generate:contracts\`, then stage and commit src/generated." >&2
  exit 1
}
