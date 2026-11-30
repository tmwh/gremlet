# Sourced by every spike script. Paths and helpers shared by machine A (this Mac) and machine B.
set -euo pipefail

SPIKE_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
HARNESSES=(claude codex omp)
export PATH="$HOME/.cargo/bin:$PATH"
export GREMLET_SPIKE_ROOT="${GREMLET_SPIKE_ROOT:-$HOME/.gremlet-spike}"
export GREMLET_SPIKE_RESULTS="${GREMLET_SPIKE_RESULTS:-$SPIKE_DIR/results}"
IMAGE="gremlet-spike-b:2"

bin() { echo "$SPIKE_DIR/target/debug/spike-$1"; }

container() { echo "gremlet-spike-b-$1"; }

build_a() { (cd "$SPIKE_DIR" && cargo build --quiet); }

# Run a spike binary inside machine B's container for one harness.
in_b() {
  local h="$1"; shift
  docker exec -u gremlin -e GREMLET_SPIKE_RESULTS=/home/gremlin/results "$(container "$h")" "$@"
}

harness_args() {
  if [ "$#" -gt 0 ] && [ "$1" != "all" ]; then printf '%s\n' "$@"; else printf '%s\n' "${HARNESSES[@]}"; fi
}
