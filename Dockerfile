FROM rust:1.100-bookworm AS build
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY src src
COPY data data
COPY migrations migrations
COPY templates templates
RUN cargo build --locked --release -j 4

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends ca-certificates python3-opencv && rm -rf /var/lib/apt/lists/*
WORKDIR /srv/takt
COPY --from=build /build/target/release/takt ./takt
COPY frontend frontend
COPY data/plates.xml data/plates.xml
COPY tools/detect.py tools/detect.py
USER 65534:65534
ENV BIND=0.0.0.0:8080
EXPOSE 8080
CMD ["./takt"]
