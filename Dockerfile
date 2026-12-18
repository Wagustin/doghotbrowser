FROM debian:trixie-slim
ARG BIN=target/x86_64-unknown-linux-musl/release/doghot
COPY ${BIN} /usr/local/bin/doghot
RUN useradd --system --create-home doghot && chmod 0755 /usr/local/bin/doghot
USER doghot
ENTRYPOINT ["/usr/local/bin/doghot"]
