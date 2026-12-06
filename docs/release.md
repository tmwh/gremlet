# Releasing Gremlet

## Rehearse

Run **Release → Run workflow** in GitHub Actions to do a dry run. Pull
requests that change the release workflow, dist configuration, Dockerfile,
or `.dockerignore` also run it, building the four Linux binary targets and
both container platforms without a macOS runner. Manual runs include both
macOS targets and the unsigned Apple Silicon desktop app by default.
Turn off **Include macOS binaries and the unsigned desktop app** for a
Linux-only run. Run the full dry run manually after changing the workspace
release profile in `Cargo.toml` or the Rust toolchain, and before tagging.
A tag always builds all six binary targets and the desktop bundle.
Neither dry-run trigger can publish a release, push to GHCR, or request a
signing identity.

CI on `master` and pull requests uses only Linux runners. When desktop
paths, worker paths, or the CI workflow change, it runs the desktop crate's
clippy and mock-runtime tests against Linux. This does not check the macOS
build, macOS-specific code, or the `.app` bundle; the macOS release job runs
the same checks on Apple Silicon and packages the app. It does not launch
the real UI.

The run summary inventories `release-bundle` (the archives, checksums, SBOMs,
and planned image digest) and `image-multiarch` (the OCI archive). The
per-target Linux `binaries-*`, intermediate `image-*`, and, when enabled,
combined `binaries-macos` and `desktop-macos` artifacts are available for
diagnostics. Assembly requires both archives for every target selected by
the trigger and the desktop ZIP when macOS is enabled. Both macOS binary
architectures build in one job on Apple Silicon: arm64 runs natively and
Intel runs under Rosetta. All binary jobs run both executables with
`--help` and check that `--version` ends with the expected source commit.
The image job starts the built amd64 image against Postgres 17 and checks
that `/healthz` returns HTTP 200 and reports the same source commit.
To inspect the binary release plan without compiling, put dist 0.34.0 on
your PATH and run `just release-plan`.

The Release workflow stamps the binaries and image with the first 12
hexadecimal characters of the checked-out commit. For stamped builds,
`gremlet --version` and `gremlet-server --version` print
`<binary> <version> (<commit>)`. The server that serves the embedded web app
reports `version` and `commit` in `GET /healthz`, on both HTTP 200 and 503.
In builds without a stamp, the binaries print only their name and version,
and the health response has `"commit": null`.

## Manual acceptance

For M1, follow the [manual and Mac acceptance checklist](deploy/m1-acceptance.md)
and record dated results against the intended release commit. The hosted
rehearsal is not a substitute for those person-run checks.

## Cut a release

1. Set the version once in `[workspace.package]` in `Cargo.toml`. Refresh
   `Cargo.lock` with `cargo update --workspace` and land both changes on
   `master`. Don't tag a commit with a different Cargo version.
2. Confirm that repository Actions policy allows the pinned actions and the
   standard Linux amd64, Linux arm64, and macOS Apple Silicon runners.
   The tag-only job uses the repository's `GITHUB_TOKEN` with
   `contents: write` to create the release and `packages: write` to push to
   GHCR, plus `id-token: write` for GitHub OIDC and Sigstore. No PAT or
   signing key is needed, and the default workflow token can stay read-only.
   Allow package creation for the namespace; if the package already exists,
   connect it to this repository and grant the repository write access in
   the package's **Manage Actions access** settings. GHCR package visibility
   is separate from repository visibility; set it deliberately before
   announcing the image. Restrict creation, updates, and deletions of
   `v*` tags to release maintainers.
3. Run **Release → Run workflow** for the intended commit with macOS
   enabled. Check that both macOS binary archives for each architecture
   and the desktop ZIP are present in `release-bundle`. Only a release
   maintainer with the owner's approval may cut the tag. After a green run,
   create an annotated `vMAJOR.MINOR.PATCH` tag on that commit and push
   only that tag. For the first release, after the version bump:

   ```sh
   git tag -a v0.0.1 <approved-master-commit> -m 'Gremlet v0.0.1'
   git push origin refs/tags/v0.0.1
   ```

The tag creates GitHub Release `v0.0.1` with 12 `.tar.gz` archives: one for
`gremlet-server` and one for `gremlet` (the `gremlet-cli` package) on each of
Linux x86-64 and arm64 with glibc or static musl, and macOS Intel and Apple
Silicon. Use the GNU builds on Linux with glibc 2.39 or newer or the musl
builds when glibc is unavailable. It also includes
`Gremlet-aarch64-unsigned.app.zip`, an Apple Silicon desktop app stamped
with the workspace version. Its checksum is covered by the signed
`SHA256SUMS` manifest; the app itself has no Developer ID signature or
notarization. The release also contains Sigstore bundles for the binary
archives and checksum manifest, SPDX SBOMs
for the two container platforms, and `gremlet-server.image.txt` with the
image's immutable digest reference. The image is pushed to
`ghcr.io/tmwh/gremlet/gremlet-server:v0.0.1` with one signed OCI index for
linux/amd64 and linux/arm64, including the BuildKit SBOM attestations. There
is no `latest` tag.

If publishing fails after the image push, the version tag may already exist
in GHCR. Check both GHCR and GitHub Releases before retrying. Re-run the
failed publish job only for the same Git tag and artifacts; don't move a
published tag. Keyless signing records the repository and workflow identity
in Sigstore's public transparency log, even if the repository or image is
private.

## Known limits of the first release

M1 is for organizations where every member is trusted. A run may use its
responsible member's personal worker, personal secrets, and personal rules.

### M1 scope decisions — December 6, 2026

- Workers cannot advertise GPUs or installed toolchains; verify those on the host before assigning work that depends on them.
- Team templates cannot declare sparse workspace paths; set them on the project or through a manual override.
- Cold placement has no time estimate; allow time for the first fetch or choose a worker that already holds the repository.
- The next team is not told which output a shared-checkout handover kept; inspect what is present before reusing it.
- Publishing, external messaging, deployment, and spending are not bound to approval gates; keep those actions under human control rather than relying on the gates for merging, hiring, and guarded calls.
- A Drive file cannot be submitted as a reviewed deliverable; use a supported deliverable such as a repository document or pull request when approval is needed.
- Credentials publish no model list: selection checks the provider, not whether that credential supports the model, and a run that reports another model is stopped rather than preventing the choice up front.
- A repository rules file cannot override an organization rule; change the organization rule through its authorized editor instead.
- On a Linux personal worker only the running worker signs, but another process running as the same user can read the key file and stop the worker through its control socket; use only trusted work on that account, because M1 adds no confinement for this.

### Verification limits

- **Compaction on Codex has not been seen with a real model.** S14 (section
  19 of the architecture) records why: the cheapest model refuses to quote its
  instructions or write long output, Codex gives the model only about 130
  tokens of a long command output, and its on-demand compaction ends the
  running turn as interrupted. The real case for US-20.7 must distinguish
  observed compaction from a recorded absence; a recorded absence is not proof
  that Codex compacted.

## Verify a release

Download the archive, its `.sigstore.json` bundle, and `SHA256SUMS` from the
same GitHub Release. From that directory, check the matching entry using
`shasum` and verify the bundle using Cosign 3:

```sh
tag=v0.0.1
archive=gremlet-cli-x86_64-unknown-linux-musl.tar.gz
identity="https://github.com/tmwh/gremlet/.github/workflows/release.yml@refs/tags/$tag"
issuer=https://token.actions.githubusercontent.com

awk -v file="$archive" '$2 == file' SHA256SUMS | shasum -a 256 -c -
cosign verify-blob --bundle "$archive.sigstore.json" \
  --certificate-identity "$identity" --certificate-oidc-issuer "$issuer" "$archive"
```

To authenticate the desktop ZIP, SBOMs, and image reference, verify `SHA256SUMS`
with `SHA256SUMS.sigstore.json` in place of the archive and bundle above.
Then check the downloaded files against that authenticated manifest. With
`gremlet-server.image.txt` verified, check and pull the image by digest:

```sh
image=$(cat gremlet-server.image.txt)
cosign verify --certificate-identity "$identity" --certificate-oidc-issuer "$issuer" "$image"
docker pull "$image"
```

For a private package, authenticate to GHCR before verifying or pulling.
