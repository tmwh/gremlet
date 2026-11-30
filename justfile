# Every task CI runs. `just check` runs the whole set locally.
set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# Everything CI runs, in the order CI runs it (nextest needs DATABASE_URL, see README).
check: fmt-check clippy test deny crate-deps proto-lint proto-breaking generated-check lint typecheck web-test web-build

# Rust
fmt-check:
    cargo fmt --all --check

fmt:
    cargo fmt --all

clippy:
    cargo clippy --workspace --all-targets --all-features --locked -- -D warnings

test:
    cargo nextest run --workspace --all-features --locked

deny:
    cargo deny --locked check

crate-deps:
    node scripts/check-crate-deps.mjs

# Protocol Buffers
proto-lint:
    buf lint

proto-breaking against="origin/master":
    scripts/buf-breaking.sh {{against}}

# Generated files
generate:
    scripts/generate.sh

generated-check:
    scripts/generate.sh --check

# TypeScript
install:
    pnpm install --frozen-lockfile

lint:
    pnpm lint

format:
    pnpm format

typecheck:
    pnpm typecheck

web-test:
    pnpm test

web-build:
    pnpm build
