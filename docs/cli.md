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
