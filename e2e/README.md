# M1 acceptance suite

Run `just e2e` with the repository's Rust toolchain, Node, pnpm and a running Docker Engine with Compose. The recipe installs the locked web dependencies and Chromium, builds the embedded web app and native binaries, runs the scripted adapter contract tests, and runs the acceptance tests against fresh instances of the actual server. On Linux, use `just e2e --with-deps` if Chromium's system libraries aren't installed.

The suite doesn't need an existing instance, a real harness, an account, an API key, or a fixed port. It uses its own loopback-only Postgres container with a temporary data directory and a fresh database per test. Each test gets an isolated server and worker home; worker keys use the file store on every OS. Worker and server processes are stopped before their scratch directory is deleted, and Compose removes its project when the suite ends.

## Adding coverage

- `acceptance.json` maps each numbered test in section 4 of the M1 specification to `US-<story>.<test>`, its execution tag, and the work packages it waits for. CI validates the IDs, tags, and package names against the specification.
- Use the Playwright fixtures in `fixtures.mjs` to run a real server, read its generated setup code, set up an admin over the API, or pair, enroll and control a worker. The worker fixture starts the real daemon and the server fixture can restart on the same port and database. Use bounded polling for state written asynchronously, not fixed sleeps.
- When **all** assertions in a stub-tagged spec test are supported, add its named test to `acceptance.spec.mjs` and clear its `waitsFor` list. When only part of a test works, write a `smoke/…` test and leave the corresponding acceptance ID pending. Mac and manual tests are not run by this recipe.
- The stub fixture provides the built `gremlet-stub-harness` and a known script as inputs for run tests. Until the worker can launch runs (WP-08 and the dispatch/gateway path), the contract suite exercises the scripted process separately; current worker tests exercise the real control and connection path, not a harness-backed run.

The stub report is written to `target/e2e/acceptance.md` and to the workflow's job summary. A registry entry without dependencies is eligible to run; only a successful result in the report says the test passed.

Smoke checks cover narrower behavior than the stories. US-01.2 still needs a missing-setting error that gives the expected form (WP-33), US-02.1 needs the full empty-instance checklist (WP-41), and US-05.3 needs removal of a worker from the platform (WP-40). The sign-in smoke check also verifies the issue list, without treating that as a pass for any Mac or full issue-list case.

WP-03's [blob transport integration test](../crates/gremlet-gateway/tests/blobs.rs) runs in the repository's Rust CI. It verifies the storage prerequisite for US-14.3, US-16.2, and US-22.4, including worker authentication and tenant isolation, but does not exercise attachments, Drive, or session sync. Those acceptance cases stay pending.

US-09.3 verifies the visible name, gremlin avatar, and role for every lead and subagent on two real teams. Separate project and team smoke checks cover plain-remote and repository-free project creation (US-08.1), project groups in reporting order, repository-access settings without workspace enforcement (US-09.2), and roster edits saved to the server (US-10.1). They do not exercise GitHub App provisioning, Drive, template hiring, a harness run, or account-aware model and effort selection and per-issue overrides (US-10.2).

The workspace policy smokes verify the worktree/blobless defaults and persisted sparse paths (US-08.2) and that unsupported checkout modes are visible but disabled (US-19.3). A separate override smoke uses a real enrolled worker to exercise the policy editor, inheritance, and value sources, without starting a run. The read-only smoke changes the role in the browser's session response because the public API cannot provision an ordinary member yet. It tests the UI's read-only behavior, not authorization; the underlying session is an owner session. Workspace materialization, lease scheduling and checkpoint handover remain pending.

The scoped-secret smokes exercise write-only organization, personal, and project settings (US-08.5) and add, replace, and delete on a selected issue (US-17.2). They use fake canaries to check the scope of browser requests and that values are absent from the secret API responses, DOM, and URL after saving, reopening, and reloading. The member-role fixture checks read-only organization and project controls, not API authorization. Run injection and precedence, answering a secret ask, and transcript handling aren't covered, so the full acceptance cases stay pending. With the embedded web app and server already rebuilt, run just these tests with `pnpm exec playwright test --config e2e/playwright.config.mjs scoped-secrets.spec.mjs`.

US-21.3 exercises all eight default issue statuses and their types across project, team, and member filters. The US-12.1 smoke creates and assigns an issue in the command palette, but it does not start a run; that acceptance case stays pending.

The US-25.5 smokes verify queue ordering by priority and oldest pending assignment, pause and resume on a team, project, and issue, and the issue hold placed by stopping a queued run before worker assignment. They do not cover global stop or stopping a worker-backed run, so the full acceptance case stays pending.
