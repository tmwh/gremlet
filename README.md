# Gremlet

Gremlet is an open-source, self-hosted platform for running a company of AI agents. You install the platform once, connect any number of workers to it, and hire, direct, and supervise teams of agents from a single interface on the web, desktop, and mobile. Gremlet does not build its own agent: the brain of every agent is an existing agent CLI (such as Claude Code, oh-my-pi, or Codex CLI) running on a worker under your own subscription or API key, and Gremlet provides the machines, workspaces, issues, budgets, approvals, and interface around it.

Status: pre-1.0. The M1 cut in the [M1 specification](docs/m1-specification.md) is built and runs from master, releases are tagged, and the product is not yet at 1.0.

## Start here

- [Install Gremlet](docs/deploy/install.md): the platform, TLS, upgrades, a worker, the desktop app, GitHub.
- [Your first hour in Gremlet](docs/getting-started.md): the first administrator and organization, people, projects, workers and harness logins, models, teams, and the first run.
- [The command line](docs/cli.md), the [limits guide](docs/limits.md), and [the API and the toolset](docs/api.md): the conventions every operation shares, the scopes a token needs, the errors, the cursors, the catalogue, and the capability map of what a person, an agent and a script each do.
- [The guides](docs/README.md): rules and context and team memory, deliverables and their reviews, moving a team between workers, the inbox and notification rules.

## Development

Prerequisites: [rustup](https://rustup.rs) (the toolchain in `rust-toolchain.toml` installs itself), [just](https://just.systems), [cargo-nextest](https://nexte.st), [cargo-deny](https://embarkstudios.github.io/cargo-deny/), [buf](https://buf.build), [sqlx-cli](https://crates.io/crates/sqlx-cli) 0.9 (`cargo install sqlx-cli --no-default-features --features postgres,rustls`), Node.js 24 with pnpm (`corepack enable`), and a Postgres to point `DATABASE_URL` at, for example `postgres://postgres@localhost:5432/postgres`. Each database test creates and drops its own database on that server, also when it panics, and the first one in a test process drops the test databases older than a minute that interrupted runs left behind and nobody is connected to. In Docker, `docker run -d -p 127.0.0.1:5432:5432 -e POSTGRES_HOST_AUTH_METHOD=trust postgres:17 -c min_dynamic_shared_memory=256MB` serves that example URL; the setting keeps the statistics Postgres holds for every table of every database out of the container's 64 MB `/dev/shm`, which many test databases would otherwise fill until new connections fail with "could not resize shared memory segment". Without `DATABASE_URL` the database tests skip locally and fail in CI, and `just generate` refuses to run, because it prepares sqlx's query metadata against a scratch database there.

```sh
pnpm install      # once, and after dependency changes
just check        # everything CI runs
just --list       # every recipe
```

The recipes: `fmt-check`, `clippy`, `test`, `deny`, `crate-deps`, `proto-lint`, `proto-breaking`, `generated-check`, `lint`, `typecheck`, `web-test`, `web-build`. Fix formatting with `just fmt` (Rust) and `just format` (TypeScript); `just generate` rewrites generated files. The layout and its dependency rules are in [docs/architecture.md](docs/architecture.md) section 16.

## Running the platform

```sh
pnpm build                                   # optional: the web app to embed
[ -f master.key ] || (umask 077 && openssl rand -base64 32 > master.key)   # once
DATABASE_URL=postgres://... GREMLET_MASTER_KEY_FILE=master.key cargo run -p gremlet-server
```

The server listens on `0.0.0.0:8080` (or `PORT`), applies migrations, and serves `/healthz`, the API under `/v1`, and the web app. The server needs a master key and refuses to start without one; the first line makes a development key once (`master.key` is ignored by git) and keeps it, because a database is bound to the key it first started with (see [deploy/](deploy/README.md#master-key)). Settings come from `PORT` and `DATABASE_URL`, a TOML file given with `--config`, and `GREMLET_*` variables (`GREMLET_LOG_FORMAT=text` for a terminal); an unknown key stops it. For a full installation see [deploy/](deploy/README.md) and [Railway](docs/deploy/railway.md).

## License

[MIT](LICENSE)
