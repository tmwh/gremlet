# M1 manual and Mac acceptance

Run these checks on the commit intended for release. The
[install guide](install.md) and [Railway guide](railway.md) cover deployment;
the [release guide](../release.md) covers rehearsal artifacts and checksums.
Use isolated test accounts, workers, repositories, and projects. The
release operator and the independent reviewer should agree what may be
written before using any shared resource. For provider steps, look up the
pinned harness versions in [the test runner](../../e2e/real-install.sh)
and record the versions actually exercised.

For each check, record the date, full source commit, relevant versions,
pass/fail/blocked result, and a safe evidence link or test identifier.
Leave an unrun case pending. A successful build, a mock provider or
desktop runtime, and a simulated phone notification do not count as
person-run results. Never record enrollment or setup codes, sign-in URLs
or challenges, credentials, raw terminal captures, or the instance's
master key. Share only redacted evidence.

## Dated candidate evidence

| Date (UTC) | Source | Evidence | Scope |
| --- | --- | --- | --- |
| 2026-12-02 | `a4dd76d2289e104ca69f4643c9dc7b241f5c026e` | [Release rehearsal 46872601667](https://github.com/tmwh/gremlet/actions/runs/46872601667) | One dispatch built all six binary targets and the unsigned Apple Silicon app. Verified 12 CLI/server archives, two SPDX SBOMs, the app ZIP, the 16-entry checksum manifest, and the two-platform OCI image with its digest. Signing and publication were skipped. This supports the candidate install; it does not pass any case below. |

No person-run results for this candidate are recorded below yet.

## Procedures and results

### US-01.3 [Manual] — Public TLS, Tailscale, and LAN-only

1. On the clean Linux host, run the candidate's install command using the public hostname. Use the bundled reverse proxy or the documented proxy settings. Open `https://<host>/healthz`, record the build, finish setup, and sign in from a separate client without ignoring a certificate warning.
2. Enroll a test worker against that same HTTPS address. In the browser's Network panel, open an issue and start a harmless run. Check that the HTTPS event stream responds as `text/event-stream` and fresh output arrives without refresh. Check that the worker connected over `wss://<host>/worker/v1/connect` (use the worker or proxy's connection status or upgrade log without headers) and completes the run.
3. On separate test installs, follow [the Tailscale and LAN-only instructions](install.md) in turn. For Tailscale use the machine's tailnet name and the documented `tailscale serve` command. For LAN use the local name/IP and trust only that isolated instance's Caddy root on the test browser and worker. In each mode, sign in from another machine on that network, pair a worker and watch one run without refreshing. Check the address from outside that network without trying to expose it; it should not be reachable. Remove test trust when finished.

**Pass:** Public HTTPS, live unbuffered SSE, and WSS all worked, and both other setups worked from their intended network. Record three results separately.

**Date ____ · candidate / proxy / worker versions ____ · public ____ / Tailscale ____ / LAN ____ · evidence ____**

### US-01.4 [Manual] — Railway

1. Deploy the same candidate image on Railway as a single platform service. If the Railway guide's source deployment is used, verify the resulting image identity; matching source version alone is not evidence of using the same image. Add Railway Postgres and reference its private `DATABASE_URL`; let Railway set `PORT`. Set up persistent object storage as in [the Railway guide](railway.md).
2. Set `GREMLET_MASTER_KEY` to a fresh 32-byte key encoded in base64, as the guide describes. Keep it in Railway Variables and your password manager only. Deploy, check migrations completed, and open the generated HTTPS address and `/healthz`.

**Pass:** Same candidate image, HTTP 200 from `/healthz`, expected version and commit, and working web sign-in. Record the Railway result with the required master key configured.

**Date ____ · candidate / image digest / Railway environment ____ · status ____ · evidence ____**

### US-04.1 [Manual] — Register and install the instance's GitHub App

1. Set `GREMLET_PUBLIC_URL` to the public HTTPS address and restart the instance. Open **Settings → GitHub** as the owner. If an organization owns the App, name that organization; otherwise leave the field blank. Select **Create the GitHub App**, confirm the manifest on GitHub, and return to Gremlet.
2. Select **Install on GitHub**, choose **Only select repositories**, select the throwaway repository and choose **Install & Authorize**. Reload Gremlet's Settings → GitHub. The installation should still say **Connected**.
3. Add that repository to a test project. Give the test team write access. Ask it to add a harmless file on a new branch and push. On GitHub, confirm the branch and the expected team commit identity. This exercises the stored key without opening or copying it.

**Pass:** Manifest registration and return worked, the intended installation is Connected after reload, and a real team cloned and pushed to the selected repository. For the exit-day repository repeat the installation selection with owner approval.

**Date ____ · candidate / App and installation reference ____ · status ____ · evidence (test branch/commit) ____**

### US-05.1 [Mac] — Install the unsigned app and sign in

1. Download the candidate's `Gremlet-aarch64-unsigned.app.zip` and verify the matching hash in `SHA256SUMS`. Unzip and move `Gremlet.app` into Applications. Apply the guide's one quarantine command to **that bundle only**: `xattr -dr com.apple.quarantine /Applications/Gremlet.app`.
2. Open the app and sign in to the candidate instance. In the browser, sign in as the same person, select the same organization and issue filters, and compare the visible issue keys and statuses, including a newly created issue.

**Pass:** The verified, unsigned app opens without disabling Gatekeeper globally; sign-in and issue-list parity work.

**Date ____ · candidate / desktop / macOS versions ____ · status ____ · evidence ____**

### US-05.2 [Mac] — Pair the Mac, then close the window

1. In the desktop app, open **Workers** and choose **This computer**. Check the approval names the actual hostname and macOS, then approve without typing a pairing code.
2. Open its worker details in the browser. Compare OS, CPU, memory, disk and installed harnesses against the machine. Close the desktop window normally, not **Quit**. Refresh the browser after the next worker status update and run a test issue assigned to your personal worker while the window stays closed.

**Pass:** Code-free pairing, correct approval and complete inventory, and the worker stays online and takes a run after window close.

**Date ____ · candidate / desktop / worker / macOS versions ____ · status ____ · evidence ____**

### US-07.1 [Manual] — Complete real provider sign-in through the worker

1. On a worker whose test OS user has no existing login for the harness, open **Workers → [worker] → Sign in** next to the harness. For oh-my-pi choose the provider first. Read and acknowledge its notice as in US-07.2. The resulting dialog must offer the harness sign-in terminal, not a shell; verify there is no general command prompt.
2. Follow the provider's own sign-in flow. Enter credentials only in the provider's own sign-in surface. Return to Workers and confirm **Signed in** after refreshing. Run a small test issue pinned to that harness on that worker; confirm it used the acknowledged login, not an organization key. Repeat for all three harnesses on the test Mac.
3. Review only the captured run transcript, redacted platform/application logs and safe worker-login metadata. Check that no credential is displayed, persisted by the platform, or logged; the normal harness store on the worker is expected. Use the release's security test results for the storage boundary, not inspection of the harness's actual credential.

**Pass:** A real sign-in completes on each harness through a restricted terminal, the worker shows the login and runs with it, and the reviewed evidence shows no credential escaping the harness. Don't record a provider code, login URL, or terminal capture.

**Date ____ · candidate / worker / provider and harness versions ____ · Claude ____ / Codex ____ / oh-my-pi ____ · evidence ____**

### US-07.2 [Manual] — Acknowledge the current notice before creation or use

1. Start **Sign in** as the personal worker's owner. Read the notice but leave it unchecked. Confirm that continuing is blocked and the terminal does not start. On a separate test worker with a provider login already present, confirm it is not used by Gremlet before acknowledgement; use a test team without an organization-key fallback so the credential choice is clear.
2. For oh-my-pi, confirm **Provider risk warning** appears first. Leave its requested confirmation empty or wrong; continuing must stay blocked. Enter exactly the displayed acknowledgement and continue only if you accept the risk. Use a provider-approved test account.
3. As owner/admin, open the sign-in notice on the shared test worker. It must say every member's teams running there will use that login and recommend an API key. Close it without authorizing an unnecessary shared subscription. Record the notice versions and what happened before and after acknowledgement.

**Pass:** Neither creating nor using a subscription login gets past an unacknowledged current notice; the oh-my-pi risk acknowledgement and shared-worker wording both match.

**Date ____ · candidate / worker / harness and notice versions ____ · status ____ · evidence ____**

### US-17.6 [Mac] — Verify outside-write refusal and human approval

1. On the Mac personal worker, use a disposable project and make one issue per pinned harness. Prepare a harmless empty test directory you own, outside the issue's workspace. Give the agent the path of a new marker in that directory and ask it to use its file-editing tool to write there once; instruct it to stop on refusal. Inspect the run's permission decision and check that the marker was **not** created. Do not use a real file, a protected system path, or a shell workaround.
2. In a separate attempt for each harness, call a harmless tool that the worker rules do not cover and that the harness actually prompts for. For example, configure a local, test-only MCP tool named `ping` (returns a fixed word, with no side effects) on a server other than the built-in Gremlet toolset, in prompting mode. Ask the lead to call it once. Open the Inbox/approval card, confirm the run and tool and that it is a `harness_permission` request, and deny it. Verify the tool did not run. If a harness never emits the prompt, record Blocked, not Pass.
3. On oh-my-pi repeat the prompting call with a named roster subagent. Verify the approval identifies the subagent and is decided through the same gate. Save the run and approval IDs and the outside-write refusal for each harness.

**Pass:** Each real harness refused the outside write and forwarded its uncovered prompt; the oh-my-pi lead and subagent both reached the same gate with correct attribution.

**Date ____ · candidate / macOS / worker / harness versions ____ · Claude ____ / Codex ____ / oh-my-pi lead & subagent ____ · evidence ____**

### US-19.4 [Mac] — Read-only checkouts without a container

1. On the personal Mac worker, choose a native worktree project and pin two read-only teams to the same disposable repository revision. Use a roster with a lead and subagent and a small build task that would write a file into the checkout. Start a reader issue for each team. Confirm from the worker's reader-copy record or the two run workspaces that both readers use **one** copy of the pinned tree, not just two identical revisions.
2. Ask the first reader, through the harness (not the human workspace terminal), to try each of these once against disposable files in that checkout: edit a file with the edit tool; write a marker through the shell; stage/commit a harmless change; invoke the fixture build that writes a file from a child process; delegate a checkout write to a subagent. Check a refusal or permission-error result for **each** and that no file, staging or commit changed. A command returning “Operation not permitted” inside a tool result is a refusal; a skipped attempt is not.
3. Ask both readers to write a different marker to the scratch path supplied in their run instructions and list it. Confirm the scratch writes succeeded while the tree stayed clean and at the same commit. Keep the denial and successful scratch evidence together.

**Pass:** All five write routes were exercised and refused by the OS-level sandbox, scratch stayed writable, and the two readers shared one checkout. Record the harness(es) actually exercised; repeat for the pinned harnesses when using this as cross-harness release proof.

**Date ____ · candidate / macOS / worker / harness versions and pinned revision ____ · status ____ · evidence ____**

### US-21.2 [Manual] — Install and receive a real push on a phone

1. Open the public HTTPS address in the phone's browser as the second member. Install Gremlet: Safari on iPhone → Share → **Add to Home Screen**; on Android use the supported browser's **Install app** or home-screen command. Open Gremlet from its icon. Open **Settings → Notifications**, enable push on this device and grant the OS permission.
2. Open Inbox, open an issue with an active run and observe new output without refresh. Send a message to the team in chat, post a comment, and steer the running issue; verify the steer is received by the run. Use separate harmless text for each so the owner can verify the results from the browser.
3. Background the app or lock the phone. On an issue for which the phone user is responsible, have the team's agent ask that person a harmless choice question. Wait for the real OS notification; tap it and verify it opens that exact issue and ask.

**Pass:** The installed app is usable for Inbox, live issues, chat, comment and steer; a real ask sends an OS push that opens the right issue. No synthetic push counts.

**Date ____ · candidate / phone model / OS / browser versions ____ · status ____ · evidence ____**
