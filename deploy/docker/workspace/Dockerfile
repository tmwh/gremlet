# The workspace base image (architecture section 7.3): the image a worker in the container
# runtime starts every harness process and background command in, when the project names no
# image of its own. The worker mounts the workspace at /workspace, the workspace's own home at
# /home/gremlet, and the harness, the toolset shim and the account home of the attempt at the
# paths the worker uses for them; it runs every process as the worker's own user ID.
#
#   docker build -t gremlet-workspace:local deploy/docker/workspace
FROM debian:trixie-slim

# git and common build tools for the agent; bubblewrap and util-linux for Codex CLI's own
# sandbox (section 3.8); curl and netcat for the worker doctor's network checks.
RUN apt-get update \
 && apt-get install -y --no-install-recommends \
      bash bubblewrap build-essential ca-certificates curl git jq less netcat-openbsd openssh-client \
      procps python3 unzip util-linux xz-utils \
 && rm -rf /var/lib/apt/lists/*

RUN mkdir -p /workspace /home/gremlet && chmod 0777 /workspace /home/gremlet

ENV HOME=/home/gremlet \
    LANG=C.UTF-8 \
    PATH=/home/gremlet/.local/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin

LABEL org.opencontainers.image.title="Gremlet workspace" \
      org.opencontainers.image.description="The base image Gremlet's container runtime starts harnesses in" \
      org.opencontainers.image.licenses="MIT"

WORKDIR /workspace
CMD ["sleep", "infinity"]
