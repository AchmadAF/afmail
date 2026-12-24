FROM rust:1-trixie AS build
WORKDIR /src
# Dependensi dibangun lebih dulu supaya lapisannya tersimpan di cache selama Cargo.lock tidak berubah.
COPY Cargo.toml Cargo.lock ./
RUN mkdir src && echo 'fn main() {}' > src/main.rs && cargo build --release --locked && rm -rf src
COPY src ./src
COPY static ./static
RUN touch src/main.rs && cargo build --release --locked

# Hanya dipakai CI (--target test); tidak ikut ke image akhir.
FROM build AS test
RUN apt-get update && apt-get install -y --no-install-recommends python3
COPY tests ./tests
RUN python3 tests/e2e.py target/release/afmail && cargo test --release --locked

FROM debian:trixie-slim
RUN useradd --uid 10001 --no-create-home --shell /usr/sbin/nologin afmail \
    && install -d -o afmail -g afmail -m 700 /data
COPY --from=build /src/target/release/afmail /usr/local/bin/afmail
USER afmail
ENV AFMAIL_DATA=/data AFMAIL_BIND=0.0.0.0:8080
VOLUME /data
EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=20s CMD ["/usr/local/bin/afmail", "health"]
ENTRYPOINT ["/usr/local/bin/afmail"]
