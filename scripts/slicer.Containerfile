FROM docker.io/library/debian:trixie-slim
RUN apt-get update \
 && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends prusa-slicer \
 && rm -rf /var/lib/apt/lists/*
