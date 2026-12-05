#!/bin/sh
# Prepares the data volume, then hands the container to process-compose.
set -eu

secrets=/data/secrets.env
umask 077

# 00001 D7: no secret has a default. Each one missing from the environment is
# generated once and kept in the volume, so every installation has its own and
# a restart reuses it. CREDENTIALS_KEY decrypts stored channel access, so
# losing this file means connecting every channel again.
for spec in POSTGRES_PASSWORD:24 AUTH_DB_PASSWORD:24 API_DB_PASSWORD:24 BETTER_AUTH_SECRET:24 CREDENTIALS_KEY:32; do
    name=${spec%%:*}
    bytes=${spec#*:}
    eval "value=\${$name:-}"
    if [ -z "$value" ] && [ -f "$secrets" ]; then
        value=$(sed -n "s/^$name=//p" "$secrets" | tail -n 1)
    fi
    if [ -z "$value" ]; then
        value=$(node -e "console.log(require('node:crypto').randomBytes($bytes).toString('hex'))")
        echo "$name=$value" >> "$secrets"
    fi
    export "$name=$value"
done

export WEB_URL="${WEB_URL:-http://localhost:3000}"
export AUTH_URL="${AUTH_URL:-http://localhost:3001}"
export API_URL="${API_URL:-http://localhost:3002}"

# The major version in the path leaves room for a pg_upgrade beside it.
pgdata=/data/postgres/18
if [ ! -f "$pgdata/PG_VERSION" ]; then
    mkdir -p "$pgdata"
    printf '%s\n' "$POSTGRES_PASSWORD" > /tmp/pgpass
    initdb --pgdata="$pgdata" --username=postgres --pwfile=/tmp/pgpass \
        --auth=scram-sha-256 --encoding=UTF8 --locale=C.UTF-8
    rm /tmp/pgpass
fi
mkdir -p /data/restate

exec process-compose up --config=/opt/pipewhere/process-compose.yaml \
    --tui=false --no-server --ordered-shutdown
