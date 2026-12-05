# Auth, API, Worker, and Web in one image, copied from the four service images
# Compose builds. Compose passes them in as named contexts; see the `app`
# service in infra/standalone/compose.yaml. PostgreSQL, Restate, and RustFS run
# as their own containers.
FROM node:26.10.0-slim

ARG TARGETARCH
ARG PROCESS_COMPOSE_VERSION=v1.124.0
ARG PROCESS_COMPOSE_SHA256_AMD64=487ce011d5324b4578d3ec1860aaa1dd3a95bd4b2b433e03791f73a23d215fd3
ARG PROCESS_COMPOSE_SHA256_ARM64=98e02400a05d1da74a6506a4ffb2682b1205b18f02ecfbfdea1005f9389fc52d

# psql runs the database setup.
RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates curl postgresql-client tini \
    && case "$TARGETARCH" in \
        amd64) sha="$PROCESS_COMPOSE_SHA256_AMD64" ;; \
        arm64) sha="$PROCESS_COMPOSE_SHA256_ARM64" ;; \
        *) echo "no process-compose checksum for $TARGETARCH" >&2; exit 1 ;; \
    esac \
    && curl -fsSL -o /tmp/pc.tar.gz \
        "https://github.com/F1bonacc1/process-compose/releases/download/$PROCESS_COMPOSE_VERSION/process-compose_linux_$TARGETARCH.tar.gz" \
    && echo "$sha  /tmp/pc.tar.gz" | sha256sum --check \
    && tar -xzf /tmp/pc.tar.gz -C /usr/local/bin process-compose \
    && rm /tmp/pc.tar.gz \
    && apt-get purge --yes curl \
    && apt-get autoremove --yes \
    && rm -rf /var/lib/apt/lists/*

COPY --from=api /usr/local/bin/api /usr/local/bin/api
COPY --from=worker /usr/local/bin/worker /usr/local/bin/worker
COPY --from=auth /app /opt/pipewhere/auth
COPY --from=web /app /opt/pipewhere/web
COPY infra/postgres/setup.sql infra/standalone/process-compose.yaml infra/standalone/start.sh infra/standalone/postgres-setup.sh /opt/pipewhere/

RUN useradd --system --create-home pipewhere \
    && mkdir /data \
    && chown pipewhere:pipewhere /data

USER pipewhere
VOLUME /data
EXPOSE 3000 3001 3002 9080
HEALTHCHECK --interval=10s --timeout=5s --start-period=60s \
    CMD node -e "Promise.all(['3000/', '3001/health', '3002/health'].map((p) => fetch('http://127.0.0.1:' + p))).then((r) => process.exit(r.every((x) => x.ok) ? 0 : 1), () => process.exit(1))"
ENTRYPOINT ["tini", "--", "/opt/pipewhere/start.sh"]
