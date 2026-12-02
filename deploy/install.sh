#!/bin/sh
# Installs Gremlet from a release (docs/deploy/install.md).
#
#   install.sh [server] [--address ADDRESS] [--port PORT] [--dir DIRECTORY] [--version TAG]
#   install.sh cli [--dir BIN_DIRECTORY] [--version TAG]
#
# server  Starts the platform, Postgres, and object storage with Docker Compose in DIRECTORY
#         (default ~/gremlet) and waits until /healthz answers. Run it again in the same
#         directory with a newer --version to upgrade; the secrets in .env are kept.
# cli     Installs the gremlet command (the worker) in BIN_DIRECTORY (default ~/.local/bin).
#
# Every file comes from the release's assets and is checked against its SHA256SUMS, and the
# checksum manifest against its Sigstore bundle when cosign is installed. GREMLET_RELEASE_BASE
# names another place to read the assets from: a URL or a directory.
set -eu

version_default=v0.0.1
repository=tmwh/gremlet
registry=ghcr.io/tmwh/gremlet/gremlet-server

say() { printf '%s\n' "$*"; }
fail() { printf 'install.sh: %s\n' "$*" >&2; exit 1; }

command=server
case "${1:-}" in
  server | cli) command=$1; shift ;;
esac

address=${GREMLET_ADDRESS:-}
port=${GREMLET_PORT:-8080}
directory=
version=${GREMLET_VERSION:-$version_default}
while [ $# -gt 0 ]; do
  case $1 in
    --address) [ $# -ge 2 ] || fail "--address needs a value"; address=$2; shift 2 ;;
    --port) [ $# -ge 2 ] || fail "--port needs a value"; port=$2; shift 2 ;;
    --dir) [ $# -ge 2 ] || fail "--dir needs a value"; directory=$2; shift 2 ;;
    --version) [ $# -ge 2 ] || fail "--version needs a value"; version=$2; shift 2 ;;
    -h | --help) sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) fail "unknown option $1 (see --help)" ;;
  esac
done
case $version in v[0-9]*.[0-9]*.[0-9]*) ;; *) fail "the version must look like v0.0.1, not $version" ;; esac

base=${GREMLET_RELEASE_BASE:-https://github.com/$repository/releases/download/$version}
identity="https://github.com/$repository/.github/workflows/release.yml@refs/tags/$version"
issuer=https://token.actions.githubusercontent.com

have() { command -v "$1" >/dev/null 2>&1; }

fetch() {
  case $base in
    http://* | https://*) curl --fail --silent --show-error --location --retry 3 --output "$2" "$base/$1" || fail "cannot download $base/$1" ;;
    file://*) cp "${base#file://}/$1" "$2" 2>/dev/null || fail "cannot read ${base#file://}/$1" ;;
    *) cp "$base/$1" "$2" 2>/dev/null || fail "cannot read $base/$1" ;;
  esac
}

sha256_of() {
  if have sha256sum; then sha256sum "$1" | cut -d ' ' -f 1; else shasum -a 256 "$1" | cut -d ' ' -f 1; fi
}

fetch_manifest() {
  fetch SHA256SUMS "$work/SHA256SUMS"
  if have cosign; then
    fetch SHA256SUMS.sigstore.json "$work/SHA256SUMS.sigstore.json"
    cosign verify-blob --bundle "$work/SHA256SUMS.sigstore.json" \
      --certificate-identity "$identity" --certificate-oidc-issuer "$issuer" \
      "$work/SHA256SUMS" >/dev/null 2>&1 || fail "the signature of SHA256SUMS is not valid for $identity"
    say "Checked the signature of SHA256SUMS."
  elif [ "${GREMLET_REQUIRE_SIGNATURE:-0}" = 1 ]; then
    fail "GREMLET_REQUIRE_SIGNATURE=1 needs cosign (https://docs.sigstore.dev/cosign/system_config/installation/)"
  else
    say "cosign is not installed, so only the checksums are checked, not who built the release."
  fi
}

fetch_asset() {
  fetch "$1" "$work/$1"
  expected=$(awk -v file="$1" '$2 == file { print $1 }' "$work/SHA256SUMS")
  [ -n "$expected" ] || fail "SHA256SUMS does not list $1"
  [ "$(sha256_of "$work/$1")" = "$expected" ] || fail "$1 does not match its checksum in SHA256SUMS"
}

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM

install_cli() {
  have tar || fail "tar is not installed"
  have sha256sum || have shasum || fail "neither sha256sum nor shasum is installed"
  case $base in http://* | https://*) have curl || fail "curl is not installed" ;; esac
  case "$(uname -s)-$(uname -m)" in
    Darwin-arm64) target=aarch64-apple-darwin ;;
    Darwin-x86_64)
      target=x86_64-apple-darwin
      [ "$(sysctl -n hw.optional.arm64 2>/dev/null || echo 0)" = 1 ] && target=aarch64-apple-darwin ;;
    Linux-x86_64 | Linux-aarch64 | Linux-arm64)
      arch=$(uname -m); [ "$arch" = arm64 ] && arch=aarch64
      libc=musl
      glibc=$(getconf GNU_LIBC_VERSION 2>/dev/null | awk '{ print $2 }')
      case $glibc in
        2.39 | 2.[4-9][0-9] | [3-9].*) libc=gnu ;;
      esac
      target=$arch-unknown-linux-$libc ;;
    *) fail "no gremlet build for $(uname -s) $(uname -m)" ;;
  esac
  bin=${directory:-$HOME/.local/bin}
  fetch_manifest
  archive=gremlet-cli-$target.tar.gz
  fetch_asset "$archive"
  mkdir "$work/unpacked"
  tar -xzf "$work/$archive" -C "$work/unpacked"
  executable=$(find "$work/unpacked" -type f -name gremlet | head -n 1)
  [ -n "$executable" ] || fail "$archive holds no gremlet executable"
  mkdir -p "$bin"
  cp "$executable" "$bin/gremlet.new" && chmod 755 "$bin/gremlet.new" && mv "$bin/gremlet.new" "$bin/gremlet"
  say "Installed gremlet $version for $target in $bin/gremlet."
  case ":$PATH:" in *":$bin:"*) ;; *) say "Add $bin to your PATH to run it as gremlet." ;; esac
  say "Next: gremlet worker pair"
}

check_prerequisites() {
  problems=
  have docker || problems="$problems
  - Docker is not installed (https://docs.docker.com/engine/install/)."
  if have docker; then
    docker info >/dev/null 2>&1 || problems="$problems
  - Docker is installed but its daemon is not reachable by this user (start it, or add the user to the docker group)."
    compose=$(docker compose version --short 2>/dev/null | sed 's/^v//') || compose=
    case $compose in
      '') problems="$problems
  - Docker Compose v2 is missing (the docker compose plugin, https://docs.docker.com/compose/install/)." ;;
      2.[0-9] | 2.1[0-9] | 2.[0-9].* | 2.1[0-9].* | [01].*) problems="$problems
  - Docker Compose $compose is too old: 2.20 or newer is needed." ;;
    esac
  fi
  have curl || problems="$problems
  - curl is not installed."
  have sha256sum || have shasum || problems="$problems
  - neither sha256sum nor shasum is installed."
  if have nc && nc -z 127.0.0.1 "$port" >/dev/null 2>&1 && [ ! -f "$directory/.env" ]; then
    problems="$problems
  - Port $port is already in use (choose another with --port)."
  fi
  parent=$directory
  while [ ! -d "$parent" ]; do parent=$(dirname "$parent"); done
  free=$(df -Pk "$parent" | awk 'NR == 2 { print int($4 / 1024) }')
  [ "${free:-0}" -ge 2048 ] || problems="$problems
  - Less than 2 GB is free in $parent."
  if [ -r /proc/meminfo ]; then
    memory=$(awk '/^MemTotal:/ { print int($2 / 1024) }' /proc/meminfo)
    [ "${memory:-0}" -ge 900 ] || problems="$problems
  - Less than 1 GB of memory: the platform and Postgres need about that much."
  fi
  [ -z "$problems" ] || fail "this machine is not ready:$problems"
}

read_value() { sed -n "s/^$1=//p" "$directory/.env" | head -n 1; }

random_text() { head -c "$1" /dev/urandom | base64 | tr -d '/+=\n' | cut -c 1-"$2"; }

install_server() {
  [ -n "$directory" ] || directory=$HOME/gremlet
  case $port in '' | *[!0-9]*) fail "--port must be a number" ;; esac
  [ "$port" -ge 1 ] && [ "$port" -le 65535 ] || fail "--port must be between 1 and 65535"

  if [ -f "$directory/.env" ]; then
    say "Found an installation in $directory: upgrading it to $version and keeping its secrets."
    address=$(read_value GREMLET_ADDRESS)
    port=$(read_value GREMLET_PORT)
    existing=1
  else
    existing=0
    if [ -z "$address" ]; then
      prompt='Address of this instance, a domain such as gremlet.example.com, or localhost [localhost]: '
      if [ -t 0 ]; then
        printf '%s' "$prompt"
        read -r address
      elif [ -r /dev/tty ] && : </dev/tty 2>/dev/null; then
        printf '%s' "$prompt" >/dev/tty
        read -r address </dev/tty
      fi
      address=${address:-localhost}
    fi
  fi
  case $address in
    '' | *[!A-Za-z0-9.:-]* | -* | .*) fail "the address must be a host name or an IP address, without a scheme or a path: $address" ;;
  esac
  check_prerequisites

  # The session cookie is Secure, so the web app signs in only over https, or on localhost. Every
  # address but localhost therefore gets https: from Tailscale, or from the proxy this script runs.
  profiles=proxy
  proxy_flags=
  bind=127.0.0.1
  url=https://$address
  tailscale=0
  case $address in
    localhost | 127.*) profiles=; url=http://$address:$port ;;
    *.ts.net) profiles=; tailscale=1 ;;
    *.local | *.lan | *.internal | *.home.arpa | *[!A-Za-z0-9-.]* | [0-9]*.[0-9]*.[0-9]*.[0-9]*) proxy_flags=--internal-certs ;;
    *.*) ;;
    *) proxy_flags=--internal-certs ;;
  esac

  fetch_manifest
  if [ -n "${GREMLET_IMAGE:-}" ]; then
    image=$GREMLET_IMAGE
  else
    fetch_asset gremlet-server.image.txt
    image=$(tr -d '[:space:]' < "$work/gremlet-server.image.txt")
    case $image in "$registry@sha256:"*) ;; *) fail "gremlet-server.image.txt does not name an image digest of $registry" ;; esac
    if have cosign; then
      cosign verify --certificate-identity "$identity" --certificate-oidc-issuer "$issuer" "$image" >/dev/null 2>&1 \
        || fail "the signature of $image is not valid for $identity"
      say "Checked the signature of the image."
    fi
  fi

  mkdir -p "$directory"
  chmod 700 "$directory"
  if [ "$existing" = 0 ]; then
    ( umask 077
      {
        echo "# Written by install.sh. Back up GREMLET_MASTER_KEY outside this machine: losing it loses every secret."
        echo "POSTGRES_PASSWORD=$(random_text 36 32)"
        echo "GREMLET_MASTER_KEY=$(head -c 32 /dev/urandom | base64)"
        echo "GREMLET_ADDRESS=$address"
        echo "GREMLET_PORT=$port"
        echo "GREMLET_BIND=$bind"
        echo "COMPOSE_PROFILES=$profiles"
        echo "GREMLET_PROXY_FLAGS=$proxy_flags"
        echo "GREMLET_URL=$url"
        echo "GREMLET_TAILSCALE=$tailscale"
        echo "GREMLET_LOG_FORMAT=json"
        echo "GREMLET_IMAGE=$image"
      } > "$directory/.env" )
  else
    ( umask 077
      grep -v '^GREMLET_IMAGE=' "$directory/.env" > "$directory/.env.new" || true
      echo "GREMLET_IMAGE=$image" >> "$directory/.env.new"
      mv "$directory/.env.new" "$directory/.env" )
    url=$(read_value GREMLET_URL)
    tailscale=$(read_value GREMLET_TAILSCALE)
  fi
  cd "$directory"

  cat > compose.yaml <<'COMPOSE'
# Written by install.sh; the settings are in .env next to it (docs/deploy/install.md).
name: gremlet

services:
  postgres:
    image: postgres:17
    restart: unless-stopped
    environment:
      POSTGRES_USER: gremlet
      POSTGRES_PASSWORD: ${POSTGRES_PASSWORD:?set POSTGRES_PASSWORD in .env}
      POSTGRES_DB: gremlet
    volumes:
      - pgdata:/var/lib/postgresql/data
    networks:
      - internal
    healthcheck:
      test: ["CMD-SHELL", "pg_isready -U gremlet -d gremlet"]
      interval: 5s
      timeout: 5s
      retries: 20

  server:
    image: ${GREMLET_IMAGE:?set GREMLET_IMAGE in .env}
    restart: unless-stopped
    environment:
      DATABASE_URL: postgres://gremlet:${POSTGRES_PASSWORD}@postgres:5432/gremlet
      GREMLET_MASTER_KEY: ${GREMLET_MASTER_KEY:?set GREMLET_MASTER_KEY in .env}
      GREMLET_LOG_FORMAT: ${GREMLET_LOG_FORMAT:-json}
      GREMLET_PUBLIC_URL: ${GREMLET_PUBLIC_URL:-}
      GREMLET_GITHUB_URL: ${GREMLET_GITHUB_URL:-}
      GREMLET_GITHUB_API_URL: ${GREMLET_GITHUB_API_URL:-}
    volumes:
      - objects:/var/lib/gremlet/objects
    ports:
      - "${GREMLET_BIND:-127.0.0.1}:${GREMLET_PORT:-8080}:8080"
    depends_on:
      postgres:
        condition: service_healthy
    networks:
      - edge
      - internal

  proxy:
    profiles: ["proxy"]
    image: caddy:2
    restart: unless-stopped
    environment:
      GREMLET_ADDRESS: ${GREMLET_ADDRESS:-localhost}
      GREMLET_PROXY_FLAGS: ${GREMLET_PROXY_FLAGS:-}
    command: ["sh", "-c", "exec caddy reverse-proxy --from $GREMLET_ADDRESS --to server:8080 $GREMLET_PROXY_FLAGS"]
    ports:
      - "80:80"
      - "443:443"
    volumes:
      - proxy_data:/data
    depends_on:
      - server
    networks:
      - edge
      - internal

networks:
  edge: {}
  internal:
    internal: true

volumes:
  pgdata: {}
  objects: {}
  proxy_data: {}
COMPOSE
  chmod 600 compose.yaml

  say "Starting Gremlet $version from $image ..."
  docker compose pull --quiet
  docker compose up --detach --remove-orphans

  say "Waiting for the server to answer (up to two minutes) ..."
  tries=0
  until curl --silent --fail --max-time 3 "http://127.0.0.1:$port/healthz" >/dev/null 2>&1; do
    tries=$((tries + 1))
    if [ "$tries" -ge 60 ]; then
      docker compose logs --tail 40 server >&2 || true
      fail "the server did not answer /healthz within two minutes; the log above shows why. Check .env in $directory, then run: docker compose up --detach"
    fi
    sleep 2
  done

  say ""
  say "Gremlet $version is running at $url"
  code=$(docker compose logs --no-color server 2>/dev/null | sed -n 's/.*"setup_code":"\([^"]*\)".*/\1/p' | tail -n 1)
  if [ -n "$code" ]; then
    say "Open it and create the first administrator with the one-time setup code: $code"
  else
    say "Open it to sign in. If the setup page is still open, its one-time code is in: docker compose logs server (run in $directory)"
  fi
  if [ "$tailscale" = 1 ]; then
    say "Give it https with Tailscale, once: tailscale serve --bg --https=443 http://127.0.0.1:$port"
  fi
  say "Keep $directory/.env private and copy GREMLET_MASTER_KEY from it to your password manager now:"
  say "without it no backup of the database or the objects can be read."
}

case $command in
  cli) install_cli ;;
  server) install_server ;;
esac
