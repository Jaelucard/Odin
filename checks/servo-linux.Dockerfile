# Jae development checks only. No AppKit or performance measurements.
FROM rust:1.93.1-slim-bookworm
RUN apt-get update && DEBIAN_FRONTEND=noninteractive apt-get install -y --no-install-recommends \
    ca-certificates curl pkg-config make g++ cmake python3 perl clang libclang-dev libgl1-mesa-dev \
    libegl1-mesa-dev libfreetype6-dev libfontconfig1-dev libx11-dev libxrandr-dev libxext-dev \
    libxkbcommon-dev libssl-dev libdbus-1-dev libudev-dev libgstreamer1.0-dev \
    libgstreamer-plugins-base1.0-dev libgstreamer-plugins-bad1.0-dev libglib2.0-dev \
    libharfbuzz-dev libunwind-dev libvulkan-dev libnss3-dev libsqlite3-dev libbz2-dev \
    libasound2-dev libpulse-dev nasm yasm git fonts-dejavu-core gstreamer1.0-tools \
    gstreamer1.0-plugins-good gstreamer1.0-plugins-base gstreamer1.0-plugins-bad \
    gstreamer1.0-libav libgl1-mesa-dri libegl-mesa0 lld
RUN rustup toolchain install 1.101.0 --profile minimal
ENV RUSTUP_TOOLCHAIN=1.101.0 CARGO_BUILD_JOBS=1 CARGO_INCREMENTAL=0 \
    CARGO_PROFILE_DEV_DEBUG=0 CARGO_TERM_COLOR=never PYTHONDONTWRITEBYTECODE=1
WORKDIR /src
