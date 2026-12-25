# Runtime image for doghot: persistent Chromium + Xvnc managed by doghotd.
#
# Run it with docker/seccomp-doghot.json and Docker's default AppArmor profile.
# Do not use seccomp=unconfined.

# Packs and signs the extension of DOGHOT_DRIVER=extension. Only the result
# reaches the image: the key is gone and no Python is added.
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979 AS extension
ARG BIN=target/release/doghot
RUN apt-get update && apt-get install -y --no-install-recommends openssl python3
COPY ${BIN} /usr/local/bin/doghot
COPY extension /src/extension
COPY docker/pack_extension.py /src/
RUN chmod 0755 /usr/local/bin/doghot \
    && version="$(doghot --version | cut -d' ' -f2)" \
    && python3 /src/pack_extension.py /src/extension "$version" /out

FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979

ARG BIN=target/release/doghot
ARG CHROMIUM_VERSION=informational

ENV DOGHOT_DISPLAY=:0 \
    DOGHOT_WINDOW_SIZE=1280x800 \
    DOGHOT_CHROMIUM=/usr/lib/chromium/chromium \
    DOGHOT_HTTP_ADDR=0.0.0.0:7300 \
    DOGHOT_PROFILE_DIR=/data/profile \
    DOGHOT_STATE_DIR=/data/state \
    DOGHOT_RFB_SOCKET=/data/state/rfb.sock \
    MALLOC_ARENA_MAX=2 \
    MALLOC_TRIM_THRESHOLD_=65536 \
    MALLOC_MMAP_THRESHOLD_=65536 \
    MALLOC_TOP_PAD_=65536 \
    HOME=/tmp

RUN apt-get update && apt-get install -y --no-install-recommends \
      at-spi2-core ca-certificates chromium dbus-daemon fonts-liberation \
      fonts-noto-color-emoji tigervnc-standalone-server xauth tini \
    && rm -rf /var/lib/apt/lists/* /var/cache/apt/* /usr/share/doc/* /usr/share/man/* /usr/share/info/* \
    && useradd --system --uid 10001 --create-home --home-dir /home/doghot doghot \
    && install -d -o 10001 -g 10001 -m 0700 /data/profile /data/state

LABEL org.opencontainers.image.description="doghot persistent Chromium runtime" \
      io.doghot.chromium-version="${CHROMIUM_VERSION}"

COPY ${BIN} /usr/local/bin/doghot
COPY docker/entrypoint.sh /usr/local/bin/doghot-entrypoint
RUN chmod 0755 /usr/local/bin/doghot /usr/local/bin/doghot-entrypoint
COPY docker/chromium-policy.json /etc/chromium/policies/managed/doghot.json
# Read last, so it wins; the entrypoint decides what the link leads to.
COPY docker/computer-policy.json /etc/chromium/computer-policy.json
COPY --from=extension /out/ /
RUN ln -s /tmp/doghot-driver-policy.json /etc/chromium/policies/managed/zz-driver.json
COPY web /app/web

VOLUME ["/data"]
EXPOSE 7300
USER 10001:10001
ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/doghot-entrypoint"]
CMD ["--config", "/data/doghot.toml"]
HEALTHCHECK --interval=30s --timeout=3s --start-period=30s --retries=3 \
  CMD ["/usr/local/bin/doghot", "healthz"]
