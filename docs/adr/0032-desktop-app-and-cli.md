# ADR-0032: The worker ships as a Tauri desktop app and as a CLI, both complete clients running the same worker library

- Status: Proposed (approved together with the architecture document)
- Date: 2026-11-30
- Architecture: sections 12.5, 16.1, 17.2 (B10)

## Context

The owner decided (D54) that the worker's client must be as good as the web client: it repeats the whole functionality of the web, and the worker comes in two variants, a GUI on Tauri and a CLI. The worker is already a library crate with a thin binary (section 2.3). The web app is a static single-page application that, in the browser, talks to its own origin and authenticates with a cookie (sections 10.1, 12.1). The worker-side crates must not link the operation registry or the database driver (section 16.1).

## Decision

1. **Desktop app (`apps/desktop`).** A Tauri shell whose webview loads the same `apps/web` build the server embeds, bundled into the app. Desktop-only screens (pairing, local worker state, local sign-in terminal) are part of `apps/web` and use a short, fixed list of IPC commands.
2. **The instance URL is configuration.** `apps/web` reads its API base URL from runtime configuration. In the desktop app it is the instance the member chose. Authentication is a bearer token kept in the OS keychain, SSE uses a fetch-based source that can send the header, sign-in through GitHub returns by the `gremlet://` deep link with PKCE, and the server allows the desktop origins in CORS for bearer requests only.
3. **The embedded worker is linked, not spawned.** The Rust side links `gremlet-worker`, runs it independently of the window, and keeps it running in the tray until the member pauses or quits. A lock in the worker's state directory lets one process, app or CLI, run the worker per identity; the app shows a running CLI worker instead of starting a second one.
4. **Pairing from the app** uses the existing pairing flow (section 4.2), confirmed by the signed-in member's own session after the D34 statement, with no code to type.
5. **CLI.** `gremlet` is the worker daemon and a complete client: one command per operation, generated at build time from the committed `api/tools.json`, plus sign-in, following, and steering a run; a terminal UI follows at P1.
6. **M1 ships an unsigned macOS development build** from a CI job on a macOS runner. Signing (Developer ID and notarization, Windows code signing, signed Linux packages) and Tauri's updater, with its update key held as a release secret and the update manifest served by the instance, are P1.

## Alternatives considered

- **Point the webview at the instance's own URL** instead of bundling the build. Cookies and same-origin work unchanged and the UI always matches the server, but the native IPC would have to be granted to a remote origin, a hostile page or a compromised instance could drive the local worker, and the app would show nothing without a connection.
- **Electron.** A mature ecosystem, but it bundles Chromium and Node.js (hundreds of megabytes, more memory) and its main process is JavaScript, so the worker would run as a separate Rust process instead of being linked.
- **The app spawns `gremlet worker` as a child process.** Keeps the app small and isolates crashes, but adds a second binary to install, update, and sign, and process supervision between the two; linking the library gives one artifact and one version.
- **A hand-written CLI.** Nicer for a few commands, but drifts from the API with every new operation; generation from the catalog is the property CLI-0 and MCP-8 need.

## Consequences

- Every screen of the web app exists in the desktop app from the first build; desktop-only features are a small, reviewable surface.
- The shared packages must not assume same origin or cookies; `@gremlet/sync` already takes its event source as an injected interface (section 12.2).
- The server gets a CORS policy for the desktop origins and a native OAuth redirect for deep links.
- CI gains a macOS job that builds the desktop app; the default `cargo` build excludes the crate because of its webview dependencies.
- The app's bundled UI can drift from the instance's version; the app checks the instance version at start and refuses beyond one minor version of skew, and auto-update (P1) keeps the drift small.
