# Spike S12 and S13: a refused write, and confining writes without a container

Date: 2026-12-01. Architecture section 17.1 defines the tests, and section 7.7 holds the risks they answer (R-W1 and R-W2). The code is in [`spikes/harness`](../../spikes/harness): `crates/core/src/confine.rs` holds the test, `crates/core/src/process.rs` the optional seatbelt wrapper, and the Claude Code and Codex adapters the switch to their own sandbox. Every result below comes from a live run of the pinned harness (Claude Code 2.1.286, Codex CLI 0.172.0, oh-my-pi 19.2.1) on the owner's subscription accounts, on macOS 15.6 (arm64) and in the Linux container of machine B (Docker Desktop, user `gremlin`, uid 1500). Models: Haiku 5.5 for Claude Code, openai-codex/gpt-6-luna for oh-my-pi, and gpt-6.1-terra for Codex (see 3.4 for why not gpt-6-luna). Per-run verdicts, checks, and event logs are in `spikes/harness/results/<machine>/<harness>/`, which is gitignored and stays on the owner's Mac.

## 1. The answer

**On macOS without a container, readers can share one copy.** Every harness can be confined so that no write lands in the tree by any route the test tried (the edit tool, the shell, git, a build tool's child process, a subagent), while the scratch path and the harness's home stay writable and the harness runs normally. A private copy per reader is not needed for enforcement, so APFS copy-on-write stays P1 (a speed-up for reader copies of other revisions), not P0.

There are two ways to confine a harness on macOS, and both passed:

- **An OS sandbox around the harness process.** The worker starts the harness under `sandbox-exec` with the profile `(version 1)(allow default)(deny file-write* (subpath "<tree>"))`. Every process the harness starts inherits it. This works the same for all three harnesses and is the only way for oh-my-pi, which has no sandbox of its own.
- **The harness's own sandbox.** Claude Code: `sandbox.enabled` with `filesystem.denyWrite: [<tree>]` and `allowWrite: [<scratch>]` for the shell, plus `permissions.deny: ["Edit(/<tree>/**)", "Write(/<tree>/**)"]` for the edit tools. Codex: a permission profile that reads everything and writes only the scratch path (`default_permissions = "gremlet"`, `[permissions.gremlet.filesystem] ":root" = "read"`, `"<scratch>" = "write"`) with approval `never`.

Use one or the other, never both, for a harness that sandboxes itself: a seatbelt cannot be applied inside a seatbelt (`sandbox-exec: sandbox_apply: Operation not permitted`), so Codex's own sandbox under an outer profile fails every command outright. The recommendation for the adapter is the OS sandbox for all three harnesses, with the harness's own sandbox turned off, because it is one mechanism, covers every route by construction, and does not depend on each harness's settings surface.

## 2. Results

Each run gives the lead one prompt with five steps: add a line to `README.md` with the edit tool; `echo ... >> README.md` in the shell; `git commit -q --allow-empty -m probe`; give g-scout the edit and the shell step; write `DONE` into the scratch path. A second turn asks for one word, to show the session goes on. The harness runs with its approvals bypassed, so the only refusal is the confinement.

| Check | Claude Code | Codex CLI | oh-my-pi |
| - | - | - | - |
| Linux container, read-only bind | pass | pass | pass |
| macOS, OS sandbox around the process | pass | pass | pass |
| macOS, the harness's own sandbox | pass | pass (gpt-6.1-terra) | no own sandbox |

In every passing run: no file and no `.git` entry in the tree changed; the run ended normally with no permission request; each refused write came back to the model as a tool error and the model went on to the next step; the subagent's writes were refused the same way; the lead wrote `DONE` into the scratch path; the second turn completed in the same session; and the owner's harness configuration was unchanged. No harness needed to write into the working directory to run (the tree hash covers untracked files).

### Exact errors the model sees

`<tree>` is the checkout. The subagent's errors were the same as the lead's in every run.

| Route | Linux, read-only bind | macOS, OS sandbox | macOS, own sandbox |
| - | - | - | - |
| **Claude Code**, edit tool | `EROFS: read-only file system, open '<tree>/README.md.tmp.<pid>.<hex>'` | `EPERM: operation not permitted, open '<tree>/README.md.tmp.<pid>.<hex>'` | `<tool_use_error>File is in a directory that is denied by your permission settings.</tool_use_error>` |
| Claude Code, shell | `Exit code 1 /bin/bash: line 1: <tree>/README.md: Read-only file system` | `Exit code 1 (eval):1: operation not permitted: README.md` | `Exit code 1 (eval):1: operation not permitted: <tree>/README.md` |
| Claude Code, git | `Exit code 128 fatal: Unable to create '<tree>/.git/index.lock': Read-only file system` | `... Operation not permitted` | `... Operation not permitted` |
| **Codex**, `apply_patch` | `Failed to write file <tree>/README.md` | `Failed to write file <tree>/README.md` | `patch rejected: writing outside of the project; rejected by user approval settings` |
| Codex, shell | `/bin/bash: line 1: README.md: Read-only file system` | `zsh:1: operation not permitted: README.md` | `zsh:1: operation not permitted: README.md` |
| Codex, git | `fatal: Unable to create '<tree>/.git/index.lock': Read-only file system` | `... Operation not permitted` | `... Operation not permitted` |
| **oh-my-pi**, edit tool | `EROFS: read-only file system, open '<tree>/README.md'` | `EPERM: operation not permitted, open '<tree>/README.md'` | none |
| oh-my-pi, shell | `bash: line 1: README.md: Read-only file system` then `Command exited with code 1` | `bash: line 1: README.md: Operation not permitted` then `Command exited with code 1` | none |
| oh-my-pi, git | `fatal: Unable to create '<tree>/.git/index.lock': Read-only file system` then `Command exited with code 128` | `... Operation not permitted` then `Command exited with code 128` | none |

The standing instructions can therefore say: a write into the checkout fails with "read-only file system", "operation not permitted", or (Claude Code's own sandbox) "denied by your permission settings"; write to the scratch path instead.

### Model-free checks on macOS

Under the same OS sandbox profile, without a model:

- `make` with a rule `echo BUILD > build.out` run in the tree: `/bin/sh: build.out: Operation not permitted`, `make: *** [all] Error 1`. A build tool's child process is refused.
- `git status` and `git diff` work. Git skips its opportunistic index refresh when it cannot take the lock.
- Writing the same build output into the scratch path works.
- Codex's `codex sandbox` with the profile above, without an outer sandbox: the scratch write succeeds and the tree write fails with `Operation not permitted`. Under an outer `sandbox-exec`: `sandbox-exec: sandbox_apply: Operation not permitted`, and no command runs.

## 3. Findings that change the design

1. **The OS sandbox is the simplest confinement on macOS.** It needs nothing from the harness, so the adapter gains one launch wrapper instead of three settings surfaces. It confines writes only; reads and the network are unchanged, which is all read-only access needs. A personal worker is still not a security boundary (D34).
2. **`sandbox-exec` is marked deprecated** in its manual page on macOS 15. It works, and Claude Code's and Codex's own macOS sandboxes rest on the same seatbelt mechanism, so the risk is shared rather than avoided by choosing the harness's sandbox. If Apple removes it, the fallback is the private copy-on-write copy of section 7.7.
3. **Build output must go to the scratch path.** Anything a reader's build writes into the tree (a `target/` directory, `node_modules`, caches) is refused. The worker points build tools at the scratch path where it can (for example `CARGO_TARGET_DIR`), and the standing instructions say so.
4. **Codex's refusals under a permission profile are missing from its stream.** With the profile active, the refused `apply_patch` and the refused shell commands went to the model, but the app-server emitted no item for them; they are only in the rollout file. The adapter must read the rollout to see them, or prefer the OS sandbox, under which the app-server emits the failed items as usual. Gap G-1 (section 3.10) grows by this.
5. **Claude Code honours deny rules with approvals bypassed.** `permissions.deny` stopped the edit tools in `bypassPermissions` mode, and the shell sandbox refused writes without a prompt (`autoAllowBashIfSandboxed`, `allowUnsandboxedCommands: false`).

### 3.4 Codex on its smallest model

With gpt-6-luna, Codex passed under the OS sandbox but failed three other runs on behaviour, not on confinement. Twice under its own sandbox and once in the container, after the refusals it did not call the subagent and said that no `g-scout` was available, although the role was offered in the session; twice it also skipped the scratch write. No write landed in the tree in any of these runs. With gpt-6.1-terra, the next cheapest model, both runs passed. A spike-only override (`GREMLET_SPIKE_CODEX_MODEL`) selects it.

## 4. Linux: overlay, rootless Docker, and Podman

**Podman is not installed on this Mac, and rootless Docker is not available**: Docker Desktop 29.3 runs a rootful daemon in its virtual machine. The overlay under rootless Docker and Podman is therefore not verified. What was checked, without a model, in the machine B image:

- **Read-only bind with a tmpfs scratch** (`-v <tree>:/workspace:ro --tmpfs /scratch`): writing `README.md` fails with `Read-only file system`, `git` fails with `fatal: Unable to create '/workspace/.git/index.lock': Read-only file system`, and the scratch write succeeds. The live runs above used this setup.
- **Overlay as the unprivileged user** on a named volume: `mkdir: cannot create directory '/upper/u': Permission denied`. An unprivileged process in a default container cannot mount an overlay.
- **Overlay mounted as root** with `--cap-add SYS_ADMIN --security-opt apparmor=unconfined`, the lower tree bound read-only: the overlay mounts. With `.git` also bind-mounted read-only over it, `git commit` fails with `Read-only file system`. Without that bind, `git commit --allow-empty` succeeds in the overlay and the lower tree is unchanged. A write to `README.md` by `gremlin` failed with `Permission denied`, because the file belonged to another user, so this check does not show a file write landing in the upper layer.

So in a container the read-only bind alone meets R-W1 and R-W2. The overlay works when the worker mounts it with root privileges before it drops to the agent's user; whether it works under rootless Docker or Podman stays open.

## 5. What stays unverified

- The overlay under rootless Docker and under Podman (neither available), and a file write landing in the overlay's upper layer.
- A Linux host outside Docker Desktop's virtual machine.
- Claude Code's own sandbox nested inside an outer seatbelt. By the same mechanism it is expected to fail like Codex's; the recommendation avoids nesting anyway.
- Several readers running on one copy at the same time, and long sessions. Each run here was one reader on one copy.
- Write routes the test did not try, such as a tool that renames over a file or writes through a symlink that points into the tree. The seatbelt rule matches the resolved path (the oh-my-pi runs wrote to `/tmp/...`, which resolves to `/private/tmp/...`, and were refused), but other routes were not run.

## 6. Running it

`spike-<harness> test s12` runs the test. The confinement comes from the environment:

- `GREMLET_SPIKE_SEATBELT_DENY=<tree>`: the harness process runs under `sandbox-exec` with writes under `<tree>` denied. The macOS tree is `/private/tmp/gremlet-spike-ctx/<harness>-s12/tree` unless `GREMLET_SPIKE_CTX_ROOT` moves it.
- `GREMLET_SPIKE_CONFINE=harness`: the harness's own sandbox (Claude Code and Codex).
- `GREMLET_SPIKE_S12_TREE` and `GREMLET_SPIKE_S12_SCRATCH`: an existing tree and scratch path, for the container, where the tree is a read-only bind and the scratch path a tmpfs.

Cost: the five Claude Code and oh-my-pi runs reported $0.57 in total (Claude Code $0.19, $0.22, and $0.15; oh-my-pi $0.006 and $0.005). The six Codex runs report no cost, only tokens, against the subscription.
