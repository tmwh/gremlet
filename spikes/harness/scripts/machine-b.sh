#!/usr/bin/env bash
# Build and start machine B for S6: one Linux container per harness, user gremlin, home
# /home/gremlin (a named volume, so a sign-in survives a restart), workspace /workspace.
# Builds the spike binaries for Linux in a throwaway Rust container and copies them in.
# Usage: scripts/machine-b.sh [up|binaries|down]
source "$(dirname "$0")/common.sh"

action="${1:-up}"

linux_binaries() {
  docker volume create gremlet-spike-cargo >/dev/null
  docker run --rm -v "$SPIKE_DIR":/src -v gremlet-spike-cargo:/usr/local/cargo/registry \
    -e CARGO_TARGET_DIR=/src/target-linux -w /src rust:1-bookworm \
    bash -c 'rustup show active-toolchain >/dev/null 2>&1 || rustup toolchain install; cargo build --quiet'
  for h in "${HARNESSES[@]}"; do
    for b in "spike-$h" spike-shim; do
      docker cp "$SPIKE_DIR/target-linux/debug/$b" "$(container "$h"):/opt/spike/bin/$b"
    done
  done
}

case "$action" in
  up)
    docker build -q -t "$IMAGE" "$SPIKE_DIR/machine-b" >/dev/null
    for h in "${HARNESSES[@]}"; do
      c="$(container "$h")"
      if ! docker inspect "$c" >/dev/null 2>&1; then
        # Codex's Linux sandbox is bubblewrap, which needs unprivileged user namespaces and a
        # mountable /proc: Docker's default seccomp profile and masked paths forbid both.
        docker run -d --name "$c" --hostname "machine-b-$h" -v "$c-home:/home/gremlin" \
          --security-opt seccomp=unconfined --security-opt systempaths=unconfined "$IMAGE" >/dev/null
        docker exec -u root "$c" chown -R gremlin:gremlin /opt/spike /home/gremlin
      else
        docker start "$c" >/dev/null
      fi
    done
    linux_binaries
    for h in "${HARNESSES[@]}"; do in_b "$h" "spike-$h" probe | jq -c '{name: .descriptor.name, version: .installation.version}'; done
    ;;
  binaries) linux_binaries ;;
  down)
    for h in "${HARNESSES[@]}"; do docker rm -f "$(container "$h")" >/dev/null 2>&1 || true; done
    echo "containers removed; volumes gremlet-spike-b-*-home keep the sign-ins (docker volume rm to drop them)"
    ;;
esac
