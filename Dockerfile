# Runtime image for doghot: persistent Chromium + Xvnc managed by doghotd.
#
# CI currently confirms Docker's default AppArmor profile with unconfined
# seccomp. Compose example (the host keeps its default AppArmor profile):
# services:
#   doghot:
#     image: doghot:latest
#     shm_size: 1g
#     security_opt:
#       - seccomp=unconfined
# The custom profile remains under evaluation in the CI matrix.
FROM debian:trixie-slim

ARG BIN=target/release/doghot
ARG CHROMIUM_VERSION=informational

ENV DOGHOT_DISPLAY=:0 \
    DOGHOT_WINDOW_SIZE=1280x800 \
    DOGHOT_CHROMIUM=/usr/bin/chromium \
    DOGHOT_HTTP_ADDR=0.0.0.0:7300 \
    DOGHOT_DATA_DIR=/data \
    DOGHOT_PROFILE_DIR=/data/profile \
    DOGHOT_STATE_DIR=/data/state \
    DOGHOT_RFB_SOCKET=/data/state/rfb.sock \
    HOME=/tmp

RUN apt-get update && apt-get install -y --no-install-recommends \
      ca-certificates chromium curl fonts-liberation fonts-noto-core procps python3 \
      fonts-noto-color-emoji tigervnc-standalone-server xauth tini \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --create-home --home-dir /home/doghot doghot \
    && install -d -o 10001 -g 10001 -m 0700 /data/profile /data/state

LABEL org.opencontainers.image.description="doghot persistent Chromium runtime" \
      io.doghot.chromium-version="${CHROMIUM_VERSION}"

COPY ${BIN} /usr/local/bin/doghot
COPY docker/entrypoint.sh /usr/local/bin/doghot-entrypoint
RUN chmod 0755 /usr/local/bin/doghot /usr/local/bin/doghot-entrypoint
COPY docker/chromium-policy.json /etc/chromium/policies/managed/doghot.json

VOLUME ["/data"]
EXPOSE 7300
USER 10001:10001
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/doghot-entrypoint"]
CMD ["serve"]
HEALTHCHECK --interval=30s --timeout=3s --start-period=30s --retries=3 \
  CMD curl --fail --silent http://127.0.0.1:7300/healthz || exit 1
