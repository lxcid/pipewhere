#!/bin/sh
# Reads the app's settings, then hands the container to process-compose.
set -eu

secrets=/data/secrets.env
umask 077

# The database's superuser password, which the PostgreSQL container also
# reads. setup.sql needs it to create the app's two roles.
if [ -z "${POSTGRES_PASSWORD:-}" ] && [ -n "${POSTGRES_PASSWORD_FILE:-}" ]; then
    POSTGRES_PASSWORD=$(cat "$POSTGRES_PASSWORD_FILE")
fi
: "${POSTGRES_PASSWORD:?set POSTGRES_PASSWORD or POSTGRES_PASSWORD_FILE to the password of the database superuser}"
export POSTGRES_PASSWORD

# 00001 D7: no secret has a default. The app's own secrets, which nothing
# outside this container reads, are generated once and kept in its volume. A
# value given in the environment wins. CREDENTIALS_KEY decrypts stored channel
# access, so losing this file means connecting every channel again.
for spec in AUTH_DB_PASSWORD:24 API_DB_PASSWORD:24 BETTER_AUTH_SECRET:24 CREDENTIALS_KEY:32; do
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

# The defaults name the containers in infra/standalone/compose.yaml. Point
# them elsewhere to use a managed PostgreSQL or Restate.
export POSTGRES_HOST="${POSTGRES_HOST:-postgres}"
export POSTGRES_PORT="${POSTGRES_PORT:-5432}"
export POSTGRES_USER="${POSTGRES_USER:-postgres}"
export POSTGRES_DB="${POSTGRES_DB:-pipewhere}"
export RESTATE_INGRESS_URL="${RESTATE_INGRESS_URL:-http://restate:8080}"
export RESTATE_ADMIN_URL="${RESTATE_ADMIN_URL:-http://restate:9070}"
# Where Restate reaches Worker in this container.
export WORKER_URL="${WORKER_URL:-http://app:9080}"

export WEB_URL="${WEB_URL:-http://localhost:3000}"
export AUTH_URL="${AUTH_URL:-http://localhost:3001}"
export API_URL="${API_URL:-http://localhost:3002}"

exec process-compose up --config=/opt/pipewhere/process-compose.yaml \
    --tui=false --no-server --ordered-shutdown
