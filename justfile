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
    cargo clippy --workspace --exclude gremlet-desktop --all-targets --all-features --locked -- -D warnings

# The binaries the tests launch are built once first and passed by path, so that parallel test
# processes do not each rebuild them and replace the file another one is starting.
test:
    cargo build --locked --all-features -p gremlet-harness --bin gremlet-stub-harness -p gremlet-cli --bin gremlet
    bin="${CARGO_TARGET_DIR:-$PWD/target}/debug"; GREMLET_STUB_HARNESS_BIN="$bin/gremlet-stub-harness" GREMLET_BIN="$bin/gremlet" cargo nextest run --workspace --exclude gremlet-desktop --all-features --locked

deny:
    cargo deny --locked check

crate-deps:
    node scripts/check-crate-deps.mjs

# The desktop app (apps/desktop). Its crate needs the platform webview, so the default
# Rust recipes exclude it and it has its own: run it, build the unsigned app, check it.
desktop-run: web-build
    pnpm --filter @gremlet/desktop tauri dev

desktop-build:
    pnpm --filter @gremlet/desktop tauri build --bundles app

desktop-check: web-build
    cargo clippy -p gremlet-desktop --all-targets --locked -- -D warnings
    cargo nextest run -p gremlet-desktop --locked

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

e2e browser_flags="": install web-build
    node e2e/real.mjs --plan
    pnpm exec playwright install chromium --only-shell {{browser_flags}}
    cargo build --locked --bin gremlet-server --bin gremlet --bin gremlet-stub-harness
    cargo test --locked -p gremlet-harness --test contract
    pnpm exec playwright test --config e2e/playwright.config.mjs

e2e-real:
    node e2e/real.mjs

release-plan:
    dist plan
