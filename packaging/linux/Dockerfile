# OpenWindow Linux CLI-only build (daemon `openwindowd` + CLI `openwindow`). Driven by scripts/package-linux.sh.
# A full Qt UI/live-wallpaper bundle is NOT produced in v0.0.1 (the Qt toolchain needs ~15 GB of build space).
# Ubuntu 22.04 = glibc 2.35 baseline. Runs on the build host's NATIVE arch: rustc segfaults under qemu-user, so
# x86_64 is cross-compiled with gcc-x86-64-linux-gnu; a native build is also made so it can be smoke-tested here.
FROM ubuntu:22.04
ENV DEBIAN_FRONTEND=noninteractive RUSTUP_HOME=/opt/rustup CARGO_HOME=/opt/cargo PATH=/opt/cargo/bin:$PATH
RUN apt-get update && apt-get install -y --no-install-recommends build-essential pkg-config cmake clang libclang-dev \
      curl ca-certificates perl golang-go binutils file \
    && if [ "$(uname -m)" != x86_64 ]; then apt-get install -y --no-install-recommends \
         gcc-x86-64-linux-gnu g++-x86-64-linux-gnu libc6-dev-amd64-cross; fi \
    && rm -rf /var/lib/apt/lists/* \
    && curl -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain stable -t x86_64-unknown-linux-gnu
WORKDIR /src
COPY . /src
# Target dir is a cache mount (kept out of the image layers); results land in /out/{x86_64,native}.
RUN --mount=type=cache,target=/opt/cargo/registry --mount=type=cache,target=/cache/target \
    set -e; export CARGO_TARGET_DIR=/cache/target; X=x86_64-unknown-linux-gnu; P="-p openwindow-daemon -p openwindow-cli"; \
    mkdir -p /out/x86_64 /out/native; \
    if [ "$(uname -m)" = x86_64 ]; then cargo build --release $P; cp /cache/target/release/openwindow* /out/x86_64/; \
    else \
      CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc \
      CXX_x86_64_unknown_linux_gnu=x86_64-linux-gnu-g++ AR_x86_64_unknown_linux_gnu=x86_64-linux-gnu-ar \
        cargo build --release --target $X $P; \
      cp /cache/target/$X/release/openwindowd /cache/target/$X/release/openwindow /out/x86_64/; \
      x86_64-linux-gnu-strip --strip-unneeded /out/x86_64/*; \
      cargo build --release $P; cp /cache/target/release/openwindowd /cache/target/release/openwindow /out/native/; \
      strip --strip-unneeded /out/native/*; \
    fi
