# Releasing Gremlet

## Rehearse

Run **Release → Run workflow** in GitHub Actions to do a dry run. Pull
requests that change the release workflow, dist configuration, Dockerfile,
or `.dockerignore` also run it, building the four Linux binary targets and
both container platforms without a macOS runner. Manual runs include both
macOS targets by default; turn off **Include both macOS targets** for a
Linux-only run. Run the full dry run manually after changing the workspace
release profile in `Cargo.toml` or the Rust toolchain, and before tagging.
A tag always builds all six binary targets. Neither dry-run trigger can
publish a release, push to GHCR, or request a signing identity.

The run summary inventories `release-bundle` (the archives, checksums, SBOMs,
and planned image digest) and `image-multiarch` (the OCI archive). The
per-target Linux `binaries-*`, combined `binaries-macos` (when enabled), and
intermediate `image-*` artifacts are available for diagnostics. Assembly
requires both archives for every target selected by the trigger. Both
macOS architectures build in one job on Apple Silicon: arm64 runs natively
and the Intel binary runs under Rosetta for its `--help` check. The Linux
jobs also execute both binaries with `--help` and start the built amd64
image against Postgres 17 to check that `/healthz` returns HTTP 200. To
inspect the binary release plan without compiling, put dist 0.34.0 on your
PATH and run `just release-plan`.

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
3. After a green dry run on the intended commit and approval to publish,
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
builds when glibc is unavailable. The release also contains `SHA256SUMS`,
Sigstore bundles for every archive and the checksum manifest, SPDX SBOMs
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

To authenticate the SBOMs and image reference as well, verify `SHA256SUMS`
with `SHA256SUMS.sigstore.json` in place of the archive and bundle above.
Then check the downloaded files against that authenticated manifest. With
`gremlet-server.image.txt` verified, check and pull the image by digest:

```sh
image=$(cat gremlet-server.image.txt)
cosign verify --certificate-identity "$identity" --certificate-oidc-issuer "$issuer" "$image"
docker pull "$image"
```

For a private package, authenticate to GHCR before verifying or pulling.
