# Every tool the test suites need, matching the CI containers (Debian trixie).
# scripts/test.sh builds this once per change to the file and reuses it.
FROM node:24-trixie-slim AS node

FROM rust:1-trixie
COPY install-postgres-client.sh /tmp/
RUN apt-get update \
 && apt-get install -y --no-install-recommends -o Dpkg::Options::=--force-unsafe-io \
      ffmpeg libarchive-tools poppler-utils socat python3-venv chromium-headless-shell \
 && sh /tmp/install-postgres-client.sh \
 && rm -rf /var/lib/apt/lists/* /tmp/install-postgres-client.sh
COPY --from=node /usr/local/bin/node /usr/local/bin/
COPY --from=node /usr/local/lib/node_modules /usr/local/lib/node_modules
RUN ln -s ../lib/node_modules/npm/bin/npm-cli.js /usr/local/bin/npm \
 && ln -s ../lib/node_modules/npm/bin/npx-cli.js /usr/local/bin/npx \
 && python3 -m venv /opt/browser && /opt/browser/bin/pip install --no-cache-dir playwright \
 && rustup component add rustfmt clippy \
 && mkdir -m 1777 /cargo && chmod -R a+rwX /usr/local/cargo /usr/local/rustup
ENV PATH=/opt/browser/bin:$PATH CHROMIUM_PATH=/usr/bin/chromium-headless-shell HAMSTER_BROWSER_TEST=1

# scripts/test.sh passes the host UID and GID. Direct runs should also avoid
# leaving root-owned build output in a mounted checkout.
ENV HOME=/tmp CARGO_HOME=/cargo
USER 1000:1000
