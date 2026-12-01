# ADR-0039: A container per process, driven through the Docker command line

- Status: Proposed (WP-09)
- Date: 2026-12-01
- Architecture: sections 7.2, 7.3, and 7.5. Builds on ADR-0035.

## Context

Section 7.3 first described one container per workspace: created on first use, stopped after the pool's idle time, started again for the next run, removed when the issue closes, with the harness and every background command started inside it with the Engine API's exec. Building it (WP-09) ran into the mounts. A container's mounts are fixed when it is created, and the account home of section 10.4 must be present only while the responsible member's attempt runs: the next attempt on the same workspace can belong to another member, and a background command started by the harness must not carry the account home with it. A long-lived container would have to hold every account home it might ever need, or be recreated for each attempt, which is the per-process design with more state to manage.

The rule that a shared worker never runs an attempt on the host (PRD WRK-6, D34, US-06 case 3, section 7.2) also needed both halves to be built: the worker cannot tell by itself whether it is personal or shared, and placement had no way to see whether a shared worker can run containers.

## Decision

1. **One container per process.** Every harness launch and every background command is one `docker run --rm --init` over the workspace, removed when its process exits. The harness's standard streams are the `docker run` client's. Suspending a workspace kills its containers, found by label; destroying it removes its directories.
2. **What a container sees.** The workspace at `/workspace` (the host directory `<root>/ws/<key>`), the workspace's own home at `/home/gremlet` (`<root>/meta/<key>/home`), the workspace's run directory and toolset socket at their host paths, the program and the files the launch names outside the host's home read-only at their host paths, and an account home only when the launch names one, which only a harness launch does. The source of that mount is the worker's account location as the worker resolves it, in one place (`ContainerRuntime::account_location`), so a change to where a harness's credentials live changes only that resolution, not this rule. Never the host's home, the Docker socket, the worker's state, or another workspace.
3. **What persists.** The workspace's home is per workspace and separate from any account home, so what an agent installs in user space (`~/.local`, `~/.cache`, `~/.npm`, `~/.cargo`, `pip install --user`) stays for the issue's later runs and is visible to its background commands. A change outside the workspace and its home, such as an `apt install`, is lost when the process exits; it belongs in the image.
4. **Hardening and limits.** The worker's own user ID, every capability dropped, `no-new-privileges`, Docker's default seccomp profile, and the CPU, memory (swap not added), and process limits of the worker's configuration.
5. **Codex's sandbox** needs user namespaces and a mountable `/proc` (spike item 4). With `--codex-sandbox namespaces`, the default, a Codex launch gets Docker's seccomp profile and masked paths relaxed and keeps its own sandbox on. With `--codex-sandbox container`, Codex runs with its sandbox off and the container is the only boundary; nothing is relaxed.
6. **The Docker command line, in machine formats only.** The worker runs `docker` with `--format json` and reads exit codes; a missing command, a daemon that does not answer, and a missing image are three named errors (`docker_missing`, `docker_daemon_down`, `docker_image_missing`). Values of the process's environment reach the container through the `docker` command's own environment (`--env NAME`), never on its command line.
7. **Personal or shared.** The runtime is chosen in the worker's configuration (`gremlet worker run --runtime container`), host by default. A worker in containers announces `runtime.container.v1` in Hello. The platform says in `Welcome.shared` on every connection whether the worker belongs to the organization rather than to one member; the worker remembers it across restarts and, while it is shared, refuses an assignment it would start on the host with `host_runtime_shared`. Placement lets a shared worker take a run only when it announced `runtime.container.v1`, else the run waits with `container_runtime_missing`. `gremlet worker doctor` fails on the host for a worker that knows it is shared.

## Alternatives considered

- **One long-lived container per workspace with exec (the first design).** Mounts are fixed at creation, so the account home could not be present for one attempt only, and background commands would share the harness's mounts. Recreating the container per attempt keeps none of its advantages.
- **The Engine API through a client library.** It adds a dependency and an HTTP client over the Docker socket for what a handful of `docker` invocations with JSON output do. Nothing the worker needs is missing from the command line.
- **Committing a container's filesystem between runs** to keep system-level changes. It turns every workspace into a private image that drifts from the base and grows without bound.
- **Letting the worker decide from its enrollment.** A pairing confirmed for the organization is shared too, and an owner can change; only the platform's row is authoritative, so it says so on every connection.

## Consequences

- What was given up from the first design: the idle-stop, restart, and removal-on-close rules have nothing to apply to, since no container outlives its process; the harness and its background commands are separate containers, so they share the workspace and its home but not `/tmp`, a process table, or signals; system-level changes do not persist; each process pays a container start (a fraction of a second).
- The program a container runs is the host's binary, mounted read-only, so the container runtime works on Linux workers only. Harness binaries in read-only volumes per pinned version, project images (WRK-13), rootless Docker and Podman, per-pool OCI runtimes such as gVisor, and disk quotas are not built.
- Docker enforces separation between workspace containers and from containers on other networks; it does not stop a workspace container from reaching the host's own addresses or the instance metadata service. That needs the operator's firewall rule of section 7.3, which the worker never installs; the doctor warns when it is missing. The remaining gap is recorded for the threat model review (WP-44).
