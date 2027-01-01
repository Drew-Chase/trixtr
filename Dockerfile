FROM node:24-trixie-slim AS web
WORKDIR /build
RUN npm i -g pnpm@12
COPY package.json pnpm-lock.yaml pnpm-workspace.yaml ./
RUN pnpm install --frozen-lockfile
COPY index.html vite.config.ts tsconfig.json tsconfig.node.json ./
COPY public public
COPY src src
RUN pnpm run build:frontend

# Debian rather than Alpine: the ONNX Runtime that finds panels is only built for glibc
FROM rust:1-trixie AS server
WORKDIR /build
COPY Cargo.toml Cargo.lock build.rs ./
COPY src-actix src-actix
# build.rs looks here for changes, and the finished interface goes into the executable
RUN mkdir src
COPY --from=web /build/target/wwwroot target/wwwroot
ARG TARGETARCH
RUN cargo build --release --locked && strip target/release/trixtr \
    && mkdir -p /out/$TARGETARCH && mv target/release/trixtr /out/$TARGETARCH/trixtr

FROM debian:trixie-slim
# par2 repairs damaged downloads, and 7-Zip opens what the built-in readers can't.
# tzdata lets TZ set the time zone the downloader's schedule goes by.
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates curl libstdc++6 par2 7zip tzdata \
    && rm -rf /var/lib/apt/lists/* \
    && mkdir /config && chown 568:568 /config
ARG TARGETARCH
# The release workflow puts the programs it already built in the place of the stage above
COPY --from=server /out/$TARGETARCH/trixtr /usr/local/bin/trixtr
ENV TRIXTR_PORT=3699 TRIXTR_CONFIG_DIR=/config TRIXTR_CONTAINER=1
# 568 is the "apps" user on TrueNAS. Any user works that can write to /config,
# and to the comic folders if Trixtr should organize or download into them.
USER 568:568
VOLUME /config
EXPOSE 3699
HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS -o /dev/null "http://127.0.0.1:${TRIXTR_PORT}/api/health" || exit 1
CMD ["trixtr"]
