# Build image for the Kindle-side code: official Rust image plus the Kindle
# Scribe target (32-bit ARM hard-float, static musl). Linking uses rust-lld,
# which ships with the toolchain, so no ARM gcc is needed.
FROM rust:1.99-slim
RUN rustup target add armv7-unknown-linux-musleabihf
ENV CARGO_TARGET_ARMV7_UNKNOWN_LINUX_MUSLEABIHF_LINKER=rust-lld
