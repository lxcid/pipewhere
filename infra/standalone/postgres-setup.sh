#!/bin/sh
# Runs the main stack's setup.sql against the configured database. A managed
# PostgreSQL may not have the database yet, so this creates it first.
set -eu
export PGHOST="$POSTGRES_HOST" PGPORT="$POSTGRES_PORT" PGUSER="$POSTGRES_USER" PGPASSWORD="$POSTGRES_PASSWORD"
exists=$(psql --dbname=postgres --tuples-only --no-align \
    --command="SELECT 1 FROM pg_database WHERE datname = '$POSTGRES_DB'")
if [ "$exists" != 1 ]; then
    createdb "$POSTGRES_DB"
fi
psql --dbname="$POSTGRES_DB" -v auth_password="$AUTH_DB_PASSWORD" -v api_password="$API_DB_PASSWORD" \
    -f /opt/pipewhere/setup.sql
