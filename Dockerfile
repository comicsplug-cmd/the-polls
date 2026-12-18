# Single-binary build for The Polls: Axum + SQLite (bundled) + Maud UI.
# The result is one static-ish executable with the stylesheet, JS, seed data
# and migrations embedded; the runtime image only needs CA certificates.

FROM rust:1.94-bookworm AS build

WORKDIR /app

# Copy the workspace manifests first so dependency compilation is cached
# independently of source edits. The dummy crate roots satisfy Cargo's
# workspace resolution without compiling the real application yet.
COPY Cargo.toml Cargo.lock ./
COPY crates/polls-core/Cargo.toml crates/polls-core/Cargo.toml
COPY crates/polls-store/Cargo.toml crates/polls-store/Cargo.toml
COPY crates/polls-service/Cargo.toml crates/polls-service/Cargo.toml
COPY crates/polls-web/Cargo.toml crates/polls-web/Cargo.toml
RUN mkdir -p crates/polls-core/src crates/polls-store/src crates/polls-service/src crates/polls-web/src \
    && printf 'pub fn placeholder() {}\\n' > crates/polls-core/src/lib.rs \
    && printf 'pub fn placeholder() {}\\n' > crates/polls-store/src/lib.rs \
    && printf 'pub fn placeholder() {}\\n' > crates/polls-service/src/lib.rs \
    && printf 'pub fn placeholder() {}\\n' > crates/polls-web/src/lib.rs \
    && printf 'fn main() {}\\n' > crates/polls-web/src/main.rs \
    && cargo build --release --locked -p polls-web || true

# Copy the real sources, assets, seed data and build script, then touch the
# crate roots so Cargo cannot reuse the placeholder fingerprints above.
COPY crates ./crates
COPY data ./data
RUN find crates -name '*.rs' -exec touch {} + \
    && cargo build --release --locked -p polls-web \
    && bytes=$(stat -c%s target/release/the-polls) \
    && echo "the-polls: ${bytes} bytes" \
    && test "$bytes" -gt 2000000

FROM debian:bookworm-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --home-dir /app --shell /usr/sbin/nologin polls \
    && mkdir -p /data/backups /app \
    && chown -R polls:polls /data /app

COPY --from=build /app/target/release/the-polls /usr/local/bin/the-polls

ENV API_BIND=0.0.0.0:8080 \
    DATABASE_URL="sqlite:///data/polls.sqlite?mode=rwc"

USER polls
WORKDIR /app
VOLUME ["/data"]
EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=5s --start-period=10s --retries=3 \
    CMD curl -fsS http://127.0.0.1:8080/api/health/ready || exit 1

CMD ["the-polls"]
