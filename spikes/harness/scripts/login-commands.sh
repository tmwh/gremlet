#!/usr/bin/env bash
# Print the sign-in command for every account home the spike needs, on machine A and machine B.
# The member runs these; the spike never signs in and never reads a login.
# Usage: scripts/login-commands.sh [a|b|s9]
source "$(dirname "$0")/common.sh"
build_a
which="${1:-a}"
case "$which" in
  a)
    for h in "${HARNESSES[@]}"; do echo "# $h, machine A"; "$(bin "$h")" login-command; done ;;
  b)
    for h in "${HARNESSES[@]}"; do
      echo "# $h, machine B"
      echo "docker exec -it -u gremlin $(container "$h") env $(in_b "$h" "spike-$h" login-command)"
    done ;;
  s9)
    for a in anthropic google; do echo "# omp with a $a subscription (D41), machine A"; "$(bin omp)" --account "$a" login-command; done ;;
esac
