# Every task CI runs. `just check` runs the whole set locally.
set shell := ["bash", "-euo", "pipefail", "-c"]

default:
    @just --list

# Everything CI runs, in the order CI runs it (nextest needs DATABASE_URL, see README).
check: fmt-check clippy test deny crate-deps source-text proto-lint proto-breaking generated-check lint typecheck web-test web-build

# Rust
fmt-check:
    cargo fmt --all --check

fmt:
    cargo fmt --all

clippy:
    cargo clippy --workspace --exclude gremlet-desktop --all-targets --all-features --locked -- -D warnings

# The binaries the tests launch are built once first and passed by path, so that parallel test
# processes do not each rebuild them and replace the file another one is starting.
# On Linux with Docker the container runtime's tests run against the workspace image and must
# not skip (GREMLET_DOCKER_TESTS=required); elsewhere they report themselves skipped.
test:
    cargo build --locked --all-features -p gremlet-harness --bin gremlet-stub-harness -p gremlet-cli --bin gremlet
    if [[ "$(uname -s)" == Linux ]] && docker info >/dev/null 2>&1; then just workspace-image; export GREMLET_DOCKER_TESTS=required; else echo "The Docker tests will report SKIPPED: they need Linux with a running Docker daemon."; fi; bin="${CARGO_TARGET_DIR:-$PWD/target}/debug"; GREMLET_STUB_HARNESS_BIN="$bin/gremlet-stub-harness" GREMLET_BIN="$bin/gremlet" cargo nextest run --workspace --exclude gremlet-desktop --all-features --locked

# The workspace base image of the container runtime (architecture section 7.3), built locally.
workspace-image:
    docker build -q -t gremlet-workspace:local deploy/docker/workspace

deny:
    cargo deny --locked check

crate-deps:
    node scripts/check-crate-deps.mjs

# The source rules the compiler cannot express: no tracker issue code in a tracked text file.
source-text:
    node scripts/check-source-text.mjs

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
    if [[ -z "${PW_TEST_CONNECT_WS_ENDPOINT:-}" ]]; then pnpm exec playwright install chromium --only-shell {{browser_flags}}; fi
    cargo build --locked --bin gremlet-server --bin gremlet --bin gremlet-stub-harness
    cargo build --locked -p gremlet-integrations --features testing --bin gremlet-fake-github
    cargo test --locked -p gremlet-harness --test contract
    if [[ "$(uname -s)" == Linux ]]; then just workspace-image; fi
    pnpm exec playwright test --config e2e/playwright.config.mjs

e2e-real:
    node e2e/real.mjs

release-plan:
    dist plan
