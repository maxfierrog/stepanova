# The server with all it can use: Claude Code and its sandbox, restic for a
# vault, and MathJax. See docs/hosting.md.
FROM rust:1-trixie AS build
WORKDIR /src
COPY . .
RUN cargo build --release --locked -p stepanova-server

FROM debian:trixie-slim
RUN apt-get update \
    && apt-get install -y --no-install-recommends bubblewrap ca-certificates \
        libssl3t64 nodejs npm procps python3 rclone restic socat \
    && npm install -g @anthropic-ai/claude-code@2.1.354 \
    && npm install --prefix /opt/mathjax mathjax-full@3.2.1 \
    && apt-get purge -y npm && apt-get autoremove -y \
    && rm -rf /var/lib/apt/lists/* /root/.npm \
    && useradd --uid 1000 --create-home stepanova \
    && install -d -o stepanova -g stepanova -m 700 /library
COPY --from=build /src/target/release/stepanova-server /usr/local/bin/
USER stepanova
VOLUME /library
EXPOSE 7830
STOPSIGNAL SIGTERM
ENTRYPOINT ["stepanova-server"]
CMD ["serve", "--dir=/library", "--address=0.0.0.0:7830", "--mathjax=/opt/mathjax"]
