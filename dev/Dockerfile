FROM rust:1-trixie
RUN apt-get update && apt-get install -y --no-install-recommends \
    clang lld llvm cmake pkg-config libxkbcommon-dev libxkbcommon-x11-dev libwayland-dev \
    libxcb1-dev libfontconfig-dev mesa-vulkan-drivers \
 && rm -rf /var/lib/apt/lists/*
RUN rustup target add x86_64-pc-windows-msvc && cargo install cargo-xwin --version 0.25.0 --locked
ENV CARGO_HOME=/cache/cargo XWIN_CACHE_DIR=/cache/xwin CARGO_TARGET_DIR=/work/target CARGO_BUILD_JOBS=4 CARGO_INCREMENTAL=1 GPUI_SHADERS_DIR=/work/dev/shaders
WORKDIR /work
