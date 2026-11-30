#!/usr/bin/env bash
# S9: oh-my-pi on another provider's subscription login (owner decision D41).
#   1. S1 to S5 and S7 again on the given omp account (default: anthropic), as issue main-<account>.
#   2. The session moved between two workspace roots on this Mac (export, import under a new
#      root, resume), reported as S6-moved under results/a-moved/omp.
# Usage: scripts/s9.sh [account] [tests|move|all]
source "$(dirname "$0")/common.sh"

account="${1:-anthropic}"; what="${2:-all}"
omp="$(bin omp)"
status=0

if [ "$what" = tests ] || [ "$what" = all ]; then
  "$omp" --account "$account" test s1 s2 s3 s4 s5 s7 || status=$?
fi

if [ "$what" = move ] || [ "$what" = all ]; then
  xfer="$GREMLET_SPIKE_ROOT/s9/omp-$account"
  moved="$GREMLET_SPIKE_ROOT/ws-moved/omp-main-$account"
  rm -rf "$xfer" "$moved"; mkdir -p "$(dirname "$xfer")" "$moved"
  issue="main-$account"
  "$omp" --account "$account" export --issue "$issue" --out "$xfer"
  GREMLET_SPIKE_MACHINE=a-moved GREMLET_SPIKE_WORKSPACE="$moved" "$omp" --account "$account" import --issue "$issue" --bundle "$xfer"
  GREMLET_SPIKE_MACHINE=a-moved GREMLET_SPIKE_WORKSPACE="$moved" "$omp" --account "$account" s6-resume --issue "$issue" --direction moved || status=$?
fi
exit "$status"
