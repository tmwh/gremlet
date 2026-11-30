#!/usr/bin/env bash
# Make sure the pinned harness versions exist on machine A, without touching the member's own
# installation. Claude Code and Codex keep every version they installed; oh-my-pi's binary updates
# itself in place, so the spike downloads its own copy of the release.
source "$(dirname "$0")/common.sh"
claude="$HOME/.local/share/claude/versions/2.1.286"
codex="$HOME/.codex/packages/standalone/releases/0.172.0-aarch64-apple-darwin/bin/codex"
omp="$HOME/.gremlet-spike/bin/omp-19.2.1"
[ -x "$claude" ] || { echo "missing $claude (install with: curl -fsSL https://claude.ai/install.sh | bash -s 2.1.286)"; exit 1; }
[ -x "$codex" ] || { echo "missing $codex"; exit 1; }
if [ ! -x "$omp" ]; then
  mkdir -p "$(dirname "$omp")"
  curl -fsSL -o "$omp.tmp" https://github.com/can1357/oh-my-pi/releases/download/v19.2.1/omp-darwin-arm64
  expected="$(curl -fsSL https://github.com/can1357/oh-my-pi/releases/download/v19.2.1/SHA256SUMS.txt | awk '/omp-darwin-arm64$/ {print $1}')"
  actual="$(shasum -a 256 "$omp.tmp" | awk '{print $1}')"
  [ "$expected" = "$actual" ] || { echo "checksum mismatch for omp-darwin-arm64"; rm -f "$omp.tmp"; exit 1; }
  chmod +x "$omp.tmp" && mv "$omp.tmp" "$omp"
fi
"$claude" --version; "$codex" --version; PI_CODING_AGENT_DIR="$(mktemp -d)" "$omp" --version
