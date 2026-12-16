FROM --platform=$BUILDPLATFORM lukemathwalker/cargo-chef:0.1.78-rust-1 AS chef

FROM --platform=$BUILDPLATFORM ghcr.io/rust-cross/cargo-zigbuild:0.25.0 AS base
# Cargo 1.93 in the zigbuild image can't parse Rune's workspace dependencies.
ENV RUSTUP_TOOLCHAIN=1.100.1
RUN rustup toolchain install "$RUSTUP_TOOLCHAIN" --profile minimal --no-self-update
COPY --from=chef /usr/local/cargo/bin/cargo-chef /usr/local/cargo/bin/
WORKDIR /src

FROM base AS plan
COPY . .
RUN cargo chef prepare --recipe-path recipe.json

# Dependencies build in their own layer, keyed on the manifests and Cargo.lock,
# so a source change reuses them from the build cache.
FROM base AS build
ARG TARGETARCH
RUN case "$TARGETARCH" in \
      amd64) echo x86_64-unknown-linux-musl ;; \
      arm64) echo aarch64-unknown-linux-musl ;; \
      *) echo "unsupported arch $TARGETARCH" >&2; exit 1 ;; \
    esac > /target \
  && rustup target add "$(cat /target)"
COPY --from=plan /src/recipe.json recipe.json
RUN cargo chef cook --release --locked --zigbuild -p piron-relay --target "$(cat /target)" --recipe-path recipe.json
COPY . .
RUN target="$(cat /target)" \
  && cargo zigbuild --release --locked -p piron-relay --target "$target" \
  && cp "target/$target/release/piron-relay" /piron-relay

FROM scratch
COPY --from=build /piron-relay /piron-relay
ENV BIND_ADDR=0.0.0.0:8080 DATA_DIR=/data
EXPOSE 8080
USER 10001:10001
ENTRYPOINT ["/piron-relay"]
