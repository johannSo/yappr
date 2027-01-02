# Yappr as a server for your other computers and phones, without a desktop.
# README.md says how to use it. From the top of the repository:
#
#   docker build -f packaging/container/Dockerfile -t yappr .
#
# That compiles everything, which takes a while. With --build-arg PROGRAM=ready
# it takes a finished program from dist/container instead: usr/bin/yappr and
# usr/lib/yappr, as the packages have them. The release does that.
ARG PROGRAM=source

FROM docker.io/library/rust:1-slim-trixie AS source
# How many jobs at once. As many as there are cores if it's empty.
ARG JOBS=
RUN apt-get update && apt-get install -y --no-install-recommends \
    build-essential clang cmake glslc pkg-config spirv-headers \
    libasound2-dev libfontconfig-dev libfreetype-dev libvulkan-dev \
    libwayland-dev libxkbcommon-dev
WORKDIR /source
COPY . .
RUN [ -z "$JOBS" ] || export CARGO_BUILD_JOBS="$JOBS"; \
    export YAPPR_RELEASE=1 CARGO_TARGET_DIR=/target && \
    cargo build --release --locked --workspace && \
    scripts/stage.sh /program/usr/bin /program/usr/lib/yappr

FROM scratch AS ready
COPY dist/container/usr/bin/yappr /program/usr/bin/yappr
COPY dist/container/usr/lib/yappr /program/usr/lib/yappr

FROM ${PROGRAM} AS program

# What the program needs from a system. Debian's, because its libraries are
# newer than those of the systems that the releases are built on.
FROM docker.io/library/debian:trixie-slim AS system
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates libasound2t64 libvulkan1 libwayland-client0 libx11-6 \
    libxext6 libxkbcommon0 mesa-vulkan-drivers
COPY --from=program /program /program
COPY LICENSE THIRD_PARTY_NOTICES.md /program/usr/share/doc/yappr/
COPY packaging/container/collect.sh /
RUN /collect.sh /program /system

# No shell and no package manager, so there is less to keep safe.
FROM scratch
LABEL org.opencontainers.image.title="Yappr" \
    org.opencontainers.image.description="Turns speech into text for your computers and phones" \
    org.opencontainers.image.source="https://github.com/johannSo/yappr" \
    org.opencontainers.image.licenses="MIT"
COPY --from=system /system /
COPY --from=system /program /
COPY --from=system --chown=1000:1000 /data /data
# The runtime folder is in the volume too. That way a second container can't
# use the same files at the same time.
ENV PATH=/usr/bin HOME=/data XDG_RUNTIME_DIR=/data/run YAPPR_CONTAINER=1
USER 1000:1000
WORKDIR /data
VOLUME /data
EXPOSE 7411
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD ["yappr", "status", "--shared"]
ENTRYPOINT ["yappr"]
CMD ["serve", "--foreground"]
