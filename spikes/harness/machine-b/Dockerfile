# Machine B of spike test S6 (docs/architecture.md section 17.1): a Linux container with another
# user, another home, and the workspace at /workspace. The three harnesses at the pinned versions.
FROM debian:bookworm-slim

ARG CLAUDE_VERSION=2.1.286
ARG CODEX_VERSION=0.172.0
ARG OMP_VERSION=19.2.1

RUN apt-get update \
 && apt-get install -y --no-install-recommends ca-certificates curl git jq procps less bubblewrap \
 && rm -rf /var/lib/apt/lists/*

RUN arch="$(uname -m)" \
 && case "$arch" in aarch64) codex_t=aarch64-unknown-linux-musl; omp_t=linux-arm64; claude_t=linux-arm64 ;; \
                    x86_64) codex_t=x86_64-unknown-linux-musl; omp_t=linux-x64; claude_t=linux-x64 ;; esac \
 && curl -fsSL "https://github.com/openai/codex/releases/download/rust-v${CODEX_VERSION}/codex-${codex_t}.tar.gz" | tar -xz -C /tmp \
 && install -m 0755 "/tmp/codex-${codex_t}" /usr/local/bin/codex && rm -f "/tmp/codex-${codex_t}" \
 && for extra in codex-code-mode-host codex-exec-server; do \
      curl -fsSL "https://github.com/openai/codex/releases/download/rust-v${CODEX_VERSION}/${extra}-${codex_t}.tar.gz" | tar -xz -C /tmp \
      && install -m 0755 "/tmp/${extra}-${codex_t}" "/usr/local/bin/${extra}" && rm -f "/tmp/${extra}-${codex_t}"; \
    done \
 && curl -fsSL -o /usr/local/bin/omp "https://github.com/can1357/oh-my-pi/releases/download/v${OMP_VERSION}/omp-${omp_t}" \
 && chmod 0755 /usr/local/bin/omp \
 && bucket="https://storage.googleapis.com/claude-code-dist-86c565f3-f756-42ad-8dfa-d59b1c096819/claude-code-releases" \
 && curl -fsSL -o /usr/local/bin/claude "$bucket/${CLAUDE_VERSION}/${claude_t}/claude" \
 && chmod 0755 /usr/local/bin/claude

RUN useradd --create-home --home-dir /home/gremlin --uid 1500 --shell /bin/bash gremlin \
 && mkdir -p /workspace /opt/spike/bin && chown gremlin:gremlin /workspace

ENV PATH=/opt/spike/bin:/usr/local/bin:/usr/bin:/bin \
    GREMLET_SPIKE_MACHINE=b \
    GREMLET_SPIKE_WORKSPACE=/workspace \
    DISABLE_AUTOUPDATER=1 \
    PI_SKIP_VERSION_CHECK=1

USER gremlin
WORKDIR /home/gremlin
CMD ["sleep", "infinity"]
