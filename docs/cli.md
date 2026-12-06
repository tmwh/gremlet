# Use Gremlet from the command line

Install `gremlet` from the [install guide](deploy/install.md). It is the same binary that runs workers, but member sign-in and worker enrollment are separate.

```sh
gremlet login https://gremlet.example.com
gremlet issue list
gremlet issue follow GRM-42
gremlet issue steer GRM-42 --body 'Keep the acceptance test focused.'
```

Sign-in prints the instance's verification address and a short code. The CLI opens the plain verification page if it can; it never puts the code in the address it opens. Use `--no-browser` to open the address yourself, on another device if needed. Sign in to the web app, enter the code, choose the organization, then review the scopes and approve. If the code is expired or has already been used, run `gremlet login` again.

`login` asks for `read` and `issues` by default. To request a different set, pass each scope explicitly, for example `--scope read --scope issues --scope workers`. The web approval decides which scopes are actually granted. An optional `--org org_…` makes login refuse a grant approved into a different organization. Run commands with the saved context, or select a saved context explicitly with `--instance` and `--org`.

The CLI keeps tokens in macOS Keychain or, on Linux, the unlocked Secret Service via `secret-tool` (usually the `libsecret-tools` package). Only the active instance and organization are stored in the CLI config directory. When necessary the CLI refreshes OAuth tokens and saves the rotated pair together. If the instance confirms the refresh token is no longer usable, the CLI drops the saved credential and asks you to sign in again. It does not save a token in a plaintext fallback.

`gremlet logout` asks the instance to revoke the OAuth sign-in, then removes the local credential and clears the active context if it matches, even if the instance does not respond. If the CLI cannot confirm revocation, end that sign-in in the instance's credential settings. Logout does not revoke a personal access token; use the instance's credential settings to revoke it.

## Headless use

Create a personal access token for **CLI and REST** in the instance. Give it only the scopes it needs. Store it in a regular file you own, readable only by you (`chmod 600`); a symbolic link is not accepted. Then run:

```sh
gremlet issue list --instance https://gremlet.example.com --org org_… --token-file /private/path/token
```

`GREMLET_TOKEN_FILE` can supply the file's path instead. The CLI reads the file for each invocation and does not copy it into the credential store. To import a PAT into an available credential store instead, use `gremlet login <origin> --org org_… --token-stdin` and supply the value on stdin. Do not pass tokens in arguments or paste them into a shell command. Remove the file yourself when you are done, and revoke the PAT in Settings when it should stop working everywhere.

`--json` puts the command result on stdout; errors and progress go to stderr. For `issue follow --json`, stdout contains one JSON event per line. An unauthenticated or expired credential exits with 3; an authenticated credential lacking permission exits with 4.

## Running a worker

The same binary is the worker. Signing a member in and pairing a machine are separate: a worker has its own key, its own state directory, and no member's credential.

```sh
gremlet worker pair --server https://gremlet.example.com
gremlet worker run
```

`pair` prints a code to confirm in the web app's Workers page, then writes the registration. It says plainly that a code someone else sent you must never be confirmed, because confirming one is what lets their computer run the organization's agents. The private key goes to the macOS Keychain or, elsewhere, to a file only your user can read; `--key-store file|keychain` chooses. `--state-dir` (or `GREMLET_WORKER_STATE_DIR`) moves the state directory, and `gremlet worker forget` deletes this machine's key and registration.

`enroll` does the same without anyone confirming: it takes an enrollment token, created in the Workers page and passed as a file with `--token-file` or as `GREMLET_ENROLLMENT_TOKEN`. Use it for a server you provision in a script; use `pair` when a person is at the machine.

`run` connects and stays connected, reconnecting with backoff. Its choices:

| Flag | Meaning |
| - | - |
| `--runtime host` (default) | Run attempts in directories on this machine, for a personal worker. |
| `--runtime container` | Run every attempt in a container. A shared worker must use this. |
| `--image`, `--network` | The workspace image containers start from and the bridge network they join. |
| `--cpus`, `--memory-mb`, `--pids` | What one container may use. |
| `--codex-sandbox namespaces\|container` | Keep Codex's own sandbox inside its container, or leave the container as the only boundary. |
| `--max-attempts` | How many attempts the worker runs at once. |
| `--web-fetch-allow-private` | Private networks, addresses or host names `web_fetch` may reach, such as `10.20.0.0/16`; none by default. |

`status` shows this machine's registration and whether a worker is running. `pause` takes no new runs while the current ones continue, `resume` takes them again, `drain` takes no new runs and stops once the current ones end, and `stop` ends the running worker now. The running worker answers these through its control socket, so they work from another terminal on the same machine.

`doctor` checks that the machine can run its worker and prints a fix for each problem; with `--runtime container` it checks the container path too. `checkout add <path>` lets the worker use a checkout you already have instead of making one, for projects whose workspace mode on this worker is `existing` — Gremlet never resets, cleans or stashes over uncommitted work there and instead waits until the checkout is clean — and `checkout list` and `checkout remove <path>` manage the list.

Two subcommands are not for people: harnesses start `mcp-shim` and `git-credential` themselves through the worker's socket for one workspace. Leave them alone.

Every command is one operation of the registry, spelled `<group> <action>`: [the API and the toolset](api.md) lists every operation, the scopes a token needs for it, and the capability map of what a person does in the interface where an agent calls a tool.
