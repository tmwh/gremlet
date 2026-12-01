#!/usr/bin/env bash
set -euo pipefail

[[ $(uname -sm) == 'Linux x86_64' ]]
bin="${GREMLET_REAL_BIN_DIR:?Set GREMLET_REAL_BIN_DIR to a fresh runner directory}"
mkdir -m 700 "$bin"
scratch=$(mktemp -d)
trap 'rm -rf -- "$scratch"' EXIT
cd "$scratch"

download() {
  local url=$1 dest=$2 digest=$3
  curl --disable --fail --silent --show-error --location --retry 2 --output "$dest" "$url"
  printf '%s  %s\n' "$digest" "$dest" | sha256sum --check --quiet
}

claude=https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases
download "$claude/2.1.286/linux-x64/claude" claude fe503f65c6289d59c23e5b21ae44f03583f997dd33a2cbfc75ab4f96fb8fc73f
install -m 0755 claude "$bin/claude"

codex=https://github.com/openai/codex/releases/download/rust-v0.172.0
target=x86_64-unknown-linux-musl
install_codex() {
  local binary=$1
  local name="$binary-$target"
  download "$codex/$name.tar.gz" "$name.tar.gz" "$2"
  tar -xzf "$name.tar.gz" "$name"
  install -m 0755 "$name" "$bin/$binary"
}
install_codex codex a2342a8f7f68f088be30620ccfe9cb84162c93a6b56177855961cda3ed6be392
install_codex codex-code-mode-host 20b0a4bcf332415a5997914c943d04af6c3627af0c379fdbf65400550e352bb4
install_codex codex-exec-server 1276ea8882a5c96fbc35fdb57c169198fe95f845dab0be864a8a0bc026efa8d5
install_codex bwrap e3968d3fdca4d9e078c118a52b2d0d76c7b55a03fc012cc210c544e9e60561d8

download https://github.com/can1357/oh-my-pi/releases/download/v19.2.1/omp-linux-x64 omp e8b937f9bf023baa147bdd300ad5421af0a6ef8b1f350c47a9a93d5fca94feca
install -m 0755 omp "$bin/omp"

just_archive=just-1.59.0-x86_64-unknown-linux-musl.tar.gz
download "https://github.com/casey/just/releases/download/1.59.0/$just_archive" "$just_archive" 409044617b6f06517c1035e55ca38c8c856ff8b650e41bc2aa1ef82d5903a23e
tar -xzf "$just_archive" just
install -m 0755 just "$bin/just"
