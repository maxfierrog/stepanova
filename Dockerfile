# The server with all it can use: Claude Code and its sandbox, restic for a
# vault, and MathJax. See docs/hosting.md.
FROM rust:1-trixie AS build
WORKDIR /src
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates crates
RUN cargo build --release --locked -p stepanova-server

FROM debian:trixie-slim
COPY docker/package.json docker/package-lock.json /usr/local/lib/stepanova/
RUN apt-get update \
    && apt-get install -y --no-install-recommends bubblewrap ca-certificates \
        libssl3t64 nodejs npm procps python3 rclone restic socat tzdata \
    && npm ci --prefix /usr/local/lib/stepanova \
    && ln -s /usr/local/lib/stepanova/node_modules/.bin/claude /usr/local/bin/ \
    && apt-get purge -y npm && apt-get autoremove -y \
    && rm -rf /var/lib/apt/lists/* /root/.npm \
    && useradd --uid 1000 --create-home stepanova \
    && install -d -o stepanova -g stepanova -m 700 /library
COPY --from=build /src/target/release/stepanova-server /usr/local/bin/
ENV STEPANOVA_DIR=/library
USER stepanova
VOLUME /library
EXPOSE 7830
STOPSIGNAL SIGTERM
ENTRYPOINT ["stepanova-server"]
CMD ["serve", "--address=0.0.0.0:7830", "--mathjax=/usr/local/lib/stepanova"]
