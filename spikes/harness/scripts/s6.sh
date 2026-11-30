#!/usr/bin/env bash
# S6: move an issue's session between machine A (this Mac) and machine B (the harness's container).
#   ab: export on A, import and resume on B.   ba: export on B, import and resume on A.
# Run ab first; ba then moves the session that ab left on B back to A.
# Usage: scripts/s6.sh <claude|codex|omp> <ab|ba> [issue]
source "$(dirname "$0")/common.sh"

h="$1"; direction="$2"; issue="${3:-main}"
c="$(container "$h")"
xfer="$GREMLET_SPIKE_ROOT/s6/$h-$direction"
rm -rf "$xfer"; mkdir -p "$(dirname "$xfer")"

case "$direction" in
  ab)
    "$(bin "$h")" export --issue "$issue" --out "$xfer"
    docker exec -u gremlin "$c" rm -rf /home/gremlin/s6-in
    docker cp "$xfer" "$c:/home/gremlin/s6-in"
    docker exec -u root "$c" chown -R gremlin:gremlin /home/gremlin/s6-in
    in_b "$h" "spike-$h" import --issue "$issue" --bundle /home/gremlin/s6-in
    status=0; in_b "$h" "spike-$h" s6-resume --issue "$issue" --direction ab || status=$?
    ;;
  ba)
    docker exec -u gremlin "$c" rm -rf /home/gremlin/s6-out
    in_b "$h" "spike-$h" export --issue "$issue" --out /home/gremlin/s6-out
    docker cp "$c:/home/gremlin/s6-out" "$xfer"
    "$(bin "$h")" import --issue "$issue" --bundle "$xfer"
    status=0; "$(bin "$h")" s6-resume --issue "$issue" --direction ba || status=$?
    ;;
  *) echo "direction must be ab or ba" >&2; exit 2 ;;
esac

mkdir -p "$GREMLET_SPIKE_RESULTS"
docker cp "$c:/home/gremlin/results/." "$GREMLET_SPIKE_RESULTS/" 2>/dev/null || true
exit "$status"
