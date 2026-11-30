#!/usr/bin/env bash
# S10 and S11 against the scripted Anthropic mock (scripts/mock_ctx.py): Claude Code only, no model
# turns. Results go to results/mock/claude/, the mock's request log to results/mock/claude/mock-requests.jsonl.
# Usage: scripts/s10-s11-mock.sh <test>...   (for example: s10-native:2 s11-main)
source "$(dirname "$0")/common.sh"
PORT="${GREMLET_SPIKE_MOCK_PORT:-18801}"
export GREMLET_SPIKE_MACHINE=mock
OUT="$GREMLET_SPIKE_RESULTS/mock/claude"
mkdir -p "$OUT"
python3 -I "$SPIKE_DIR/scripts/mock_ctx.py" "$PORT" "$OUT/mock-requests.jsonl" &
MOCK=$!
trap 'kill $MOCK 2>/dev/null || true' EXIT
sleep 1
GREMLET_SPIKE_ANTHROPIC_BASE_URL="http://127.0.0.1:$PORT" "$(bin claude)" test "$@"
