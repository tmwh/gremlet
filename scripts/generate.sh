#!/usr/bin/env bash
# Regenerates every generated file that is committed: `just generate`.
# With --check (`just generated-check`, run by CI) it fails when regenerating
# changes the working tree, which means a generated file is out of date.
#
# Generators, in order (docs/architecture.md sections 9.1, 12.1, 16.1, and 16.3):
#   - api/openapi.json and api/tools.json from the operation registry
#   - sqlx offline query metadata for gremlet-db (crates/gremlet-db/.sqlx), which
#     needs sqlx-cli and a Postgres in DATABASE_URL: the metadata is prepared
#     against a scratch database on that server, created and dropped here
# Still to hook in as their deliverables land:
#   - the TypeScript API types in packages/api-client from api/openapi.json
#   - the CSS variables and the React Native module from packages/tokens
set -euo pipefail

cd "$(git rev-parse --show-toplevel)"

api_documents() {
  cargo run --quiet --locked -p gremlet-ops --bin gremlet-api-docs -- api
}

sqlx_metadata() {
  if [[ -z "${DATABASE_URL:-}" ]]; then
    echo "DATABASE_URL must name a Postgres to prepare the sqlx query metadata against (see README)." >&2
    exit 1
  fi
  local scratch="${DATABASE_URL%/*}/gremlet_generate"
  sqlx database drop -y --database-url "${scratch}" >/dev/null
  sqlx database create --database-url "${scratch}"
  sqlx migrate run --source crates/gremlet-db/migrations --database-url "${scratch}" >/dev/null
  (cd crates/gremlet-db && DATABASE_URL="${scratch}" cargo sqlx prepare -- --all-targets --all-features --locked >/dev/null)
  sqlx database drop -y --database-url "${scratch}" >/dev/null
}

generate() {
  api_documents
  sqlx_metadata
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
