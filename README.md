# Gremlet

Gremlet is an open-source, self-hosted platform for running a company of AI agents. You install the platform once, connect any number of workers to it, and hire, direct, and supervise teams of agents from a single interface on the web, desktop, and mobile. Gremlet does not build its own agent: the brain of every agent is an existing agent CLI (such as Claude Code, oh-my-pi, or Codex CLI) running on a worker under your own subscription or API key, and Gremlet provides the machines, workspaces, issues, budgets, approvals, and interface around it.

Status: pre-alpha, design phase.

See the [product requirements document](docs/product-requirements.md).

## Development

Prerequisites: [rustup](https://rustup.rs) (the toolchain in `rust-toolchain.toml` installs itself), [just](https://just.systems), [cargo-nextest](https://nexte.st), [cargo-deny](https://embarkstudios.github.io/cargo-deny/), [buf](https://buf.build), Node.js 24 with pnpm (`corepack enable`), and a Postgres to point `DATABASE_URL` at, for example `postgres://postgres@localhost:5432/postgres`. Without `DATABASE_URL` the database test skips locally and fails in CI.

```sh
pnpm install      # once, and after dependency changes
just check        # everything CI runs
just --list       # every recipe
```

The recipes: `fmt-check`, `clippy`, `test`, `deny`, `crate-deps`, `proto-lint`, `proto-breaking`, `generated-check`, `lint`, `typecheck`, `web-test`, `web-build`. Fix formatting with `just fmt` (Rust) and `just format` (TypeScript); `just generate` rewrites generated files. The layout and its dependency rules are in [docs/architecture.md](docs/architecture.md) section 16.

## License

[MIT](LICENSE)
