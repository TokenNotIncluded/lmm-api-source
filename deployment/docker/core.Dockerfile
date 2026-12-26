FROM rust:1.100.0-bookworm@sha256:ade39a710ef85f3506cffcfec3e8a24ba090badef1dff2fb798f71d878833fea AS build
WORKDIR /src/services/core
COPY services/core/Cargo.toml services/core/Cargo.lock services/core/build.rs ./
COPY contracts/proto /src/contracts/proto
COPY services/core/src ./src
COPY services/core/schema ./schema
COPY services/extensions/internal/modules/toolmarket/builtin_catalog.json /src/services/extensions/internal/modules/toolmarket/builtin_catalog.json
COPY deployment/postgres/grant-core-runtime.sql /src/deployment/postgres/grant-core-runtime.sql
# Bound formal image compilation independently of runtime container limits.
ARG CARGO_BUILD_JOBS=2
RUN AWS_LC_SYS_USE_SYSTEM=0 cargo build --locked --release --jobs "${CARGO_BUILD_JOBS}" --bin lmm-core

FROM scratch AS binaries
COPY --from=build /src/services/core/target/release/lmm-core /lmm-core

FROM debian:bookworm-slim@sha256:7c7b2c966bc9ee8cedfeef67e0e279108992c77681fa595db4a9d65c06ccc587 AS runtime
# Keep runtime packages and their dependencies on the immutable snapshot from
# which this digest-pinned Debian base was created.
RUN set -eux; \
    sed -i \
      -e 's#http://deb.debian.org/debian-security#http://snapshot.debian.org/archive/debian-security/20261005T000000Z#' \
      -e 's#http://deb.debian.org/debian#http://snapshot.debian.org/archive/debian/20261005T000000Z#' \
      /etc/apt/sources.list.d/debian.sources; \
    apt-get -o Acquire::Check-Valid-Until=false update; \
    apt-get install --no-install-recommends -y \
      ca-certificates=20250419~deb12u1 \
      curl=7.88.1-10+deb12u15; \
    rm -rf /var/lib/apt/lists/* \
    && mkdir -p /run/lmm-core-rpc \
    && chown 65532:65532 /run/lmm-core-rpc \
    && chmod 0700 /run/lmm-core-rpc
COPY --from=build /src/services/core/target/release/lmm-core /usr/bin/lmm-core
COPY LICENSE NOTICE THIRD-PARTY-LICENSES.md /usr/share/licenses/lmm/
USER 65532:65532
EXPOSE 8080
HEALTHCHECK --interval=10s --timeout=3s --start-period=10s --retries=3 \
    CMD curl --fail --silent --max-time 2 http://127.0.0.1:8080/health/live || exit 1
ENTRYPOINT ["/usr/bin/lmm-core"]
CMD ["--config", "/etc/lmm.conf.d/core.toml"]
