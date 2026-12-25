# Throwaway layer over the released image: test tools, the packed extensions and
# the policy. Nothing here is meant to ship.
ARG BASE
FROM ${BASE}
USER root
RUN apt-get update && apt-get install -y --no-install-recommends xdotool socat scrot x11-utils
COPY out/ /
USER 10001:10001
