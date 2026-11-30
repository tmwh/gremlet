#!/usr/bin/env bash
# Checks the .proto sources for breaking changes against a baseline commit:
# `just proto-breaking [ref]`, origin/master by default.
#
# The baseline is exported with git archive, so the commit only has to exist
# locally: no network, no credentials, and a shallow clone is enough.
# A baseline from before the protocol existed has nothing to break, so the
# check is skipped for it.
set -euo pipefail

against="${1:-origin/master}"
cd "$(git rev-parse --show-toplevel)"

if ! commit="$(git rev-parse --verify --quiet "${against}^{commit}")"; then
  echo "buf breaking: cannot resolve '${against}'; fetch it first." >&2
  exit 1
fi

if ! git cat-file -e "${commit}:buf.yaml" 2>/dev/null; then
  echo "buf breaking: ${against} has no buf.yaml, so there is no baseline yet; skipping."
  exit 0
fi

baseline="$(mktemp -d)"
trap 'rm -rf "${baseline}"' EXIT
git archive "${commit}" buf.yaml proto | tar -x -C "${baseline}"
buf breaking --against "${baseline}"
echo "buf breaking: no breaking changes against ${against}."
