#!/bin/sh
# Compose's postgres image creates the database itself; here initdb does not,
# so this creates it before running the same setup.sql.
set -eu
export PGHOST=127.0.0.1 PGUSER=postgres PGPASSWORD="$POSTGRES_PASSWORD"
if [ -z "$(psql --dbname=postgres --tuples-only --command="SELECT 1 FROM pg_database WHERE datname = 'pipewhere'")" ]; then
    createdb pipewhere
fi
psql --dbname=pipewhere -v auth_password="$AUTH_DB_PASSWORD" -v api_password="$API_DB_PASSWORD" \
    -f /opt/pipewhere/setup.sql
