#!/usr/bin/env bash
# Regenerates every generated file that is committed: `just generate`.
# With --check (`just generated-check`, run by CI) it fails when regenerating
# changes the working tree, which means a generated file is out of date.
#
# Nothing is generated yet, so the check passes trivially today. This is where
# generators hook in: add each one to generate() below as its deliverable
# lands. Planned (docs/architecture.md sections 12.1, 16.1, and 16.3):
#   - sqlx offline query metadata for gremlet-db
#   - api/openapi.json and api/tools.json from the operation registry
#   - the TypeScript API types in packages/api-client from api/openapi.json
#   - the CSS variables and the React Native module from packages/tokens
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

generate() {
  :
}

tree_state() {
  { git status --porcelain=v1 --untracked-files=all; git diff; } | shasum -a 256
}

if [[ "${1:-}" != "--check" ]]; then
  generate
  exit 0
fi

before="$(tree_state)"
generate
if [[ "$(tree_state)" != "${before}" ]]; then
  echo "Generated files are out of date. Run 'just generate' and commit the result:" >&2
  git status --short >&2
  exit 1
fi
echo "Generated files are up to date."
