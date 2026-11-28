# Build environment for the TrimUI Brick (aarch64, tg5040 platform).
# Debian bullseye ships glibc 2.31, which is older than the glibc on the
# device, so binaries built here load there. SDL2 is linked dynamically and
# resolved against the device's own libSDL2 at runtime.
FROM debian:bullseye-slim

# bullseye is end-of-life, so its packages live on archive.debian.org.
RUN rm -f /etc/apt/sources.list.d/* \
    && printf '%s\n' \
        'deb http://archive.debian.org/debian bullseye main' \
        'deb http://archive.debian.org/debian-security bullseye-security main' \
        > /etc/apt/sources.list \
    && apt-get -o Acquire::Check-Valid-Until=false update && apt-get install -y --no-install-recommends \
        ca-certificates curl gcc libc6-dev libsdl2-dev pkg-config zip \
    && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable --component clippy \
    && chmod -R a+rX /opt/rustup /opt/cargo
