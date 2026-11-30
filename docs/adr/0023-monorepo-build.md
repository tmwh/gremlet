# ADR-0023: One repository: Cargo and pnpm workspaces, just, GitHub Actions, cargo-dist

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 16

## Context

M0 exit criteria: "Rust workspace and TypeScript clients in one monorepo; CI and release pipeline". WRK-1: worker binaries for Linux and macOS on two architectures each, Windows later. Section 10: signed releases, reproducible where practical. The server, worker, API, and protocol must be compatible across one minor version.

## Decision

One repository with a Cargo workspace (`crates/`) and a pnpm workspace (`apps/`, `packages/`). Tasks are `just` recipes that CI and developers both run. CI is GitHub Actions: formatting, clippy, nextest with Postgres, cargo-deny, buf, generated-file checks, biome, tsc, vitest, web build, and an end-to-end suite with a stub harness. Releases are built by `cargo-dist` for all targets, with multi-architecture images, checksums, cosign signatures, and an SBOM. Everything shares one version number.

## Alternatives considered

- **Separate repositories for platform, worker, and web.** The API schema, the protocol, and their consumers change together; separate repositories turn every such change into a coordinated release.
- **Nx or Turborepo as the top-level orchestrator.** Useful for large TypeScript graphs; here Cargo already orchestrates the Rust side and the TypeScript side is small.
- **Bazel.** Hermetic and reproducible, at a cost in complexity that the project's size does not justify.

## Consequences

- A change to an operation updates the server, the OpenAPI document, the TypeScript client, and the tool catalog in one pull request.
- Crate dependency rules keep the worker binary free of server-only dependencies.
- Real-harness contract tests run nightly with real accounts, outside the pull request path.

## Note (2026-11-30, M0 B3)

The platform server's Dockerfile is in the repository root, not in `deploy/docker` as section 16.1 first placed it. INS-12 (D53) asks for a root Dockerfile, because container hosts such as Railway build the root by default. There is one server image: Compose in `deploy/compose` builds the root Dockerfile, and `deploy/docker` keeps only the worker and workspace images.
