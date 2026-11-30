# ADR-0021: Workspace runtimes on the worker and a capacity provider interface on the platform

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: section 7

## Context

D4: workers run on personal computers (git worktree), servers (containers), and autoscaled cloud or Kubernetes capacity. WRK-6: worktree and container isolation in the MVP, microVM later. PRD section 10: on shared workers, containers with no host home, no Docker socket, no other workspace; worktree-only isolation limited to personal workers. WRK-18 (P1): pluggable autoscaling providers.

## Decision

Two interfaces. On the worker, `WorkspaceRuntime` (ensure, spawn, suspend, destroy) has implementations for a host directory (worktree or plain folder) and for a Docker-compatible container, later a pod-local mode and microVMs; everything above it is identical. On the platform, `CapacityProvider` (create, destroy, list) creates units that boot a worker with a single-use enrollment token; a scaler reconciles units against queued runs. In Kubernetes the unit is one pod per workspace with the worker as a sidecar. Host-directory workspaces are placed only on a personal worker for its owner, or on a pool an admin explicitly marked trusted.

## Alternatives considered

- **Always containers, including on laptops.** Uniform isolation, but D4 chooses worktrees on personal computers, Docker is not present on every laptop, and working in the member's own checkout (WRK-20) is the point of a personal worker.
- **The platform drives Docker or Kubernetes directly, no worker in the unit.** Splits execution into two code paths and gives the platform credentials to every machine.
- **Docker-in-Docker in Kubernetes.** Needs privileged pods.

## Consequences

- Containers mount the workspace at /workspace everywhere, which also solves the stable-path problem there (ADR-0011).
- The worker that manages containers holds the Docker socket and is part of the trusted computing base.
- Harness binaries are mounted from version-pinned volumes, not baked into project images, with their helpers (Codex CLI on Linux needs `codex-code-mode-host` and `codex-exec-server` beside `codex`).
- Codex CLI's own sandbox (bubblewrap) needs unprivileged user namespaces and a mountable `/proc` inside the container; Docker's defaults forbid both. A container runtime either allows them for Codex containers or runs Codex with its sandbox off and the container as the only boundary (architecture section 3.8; M0 spike test S6).
