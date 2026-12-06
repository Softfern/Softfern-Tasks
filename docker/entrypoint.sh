#!/bin/sh
# Starts the API. When DATABASE_URL or JWT_SECRET are not set, they are read
# from generated secret files (see docker-compose.yml). Secrets are never echoed.
set -eu

SECRETS_DIR="${SECRETS_DIR:-/secrets}"

generate() {
    file="$SECRETS_DIR/$1"
    if [ ! -s "$file" ]; then
        head -c 48 /dev/urandom | base64 | tr -dc 'A-Za-z0-9' > "$file.tmp"
        mv "$file.tmp" "$file"
        echo "generated $1"
    fi
    # Readable by the PostgreSQL and API containers that share this volume.
    chmod 0444 "$file"
}

if [ "${1:-}" = "generate-secrets" ]; then
    mkdir -p "$SECRETS_DIR"
    generate postgres_password
    generate jwt_secret
    exit 0
fi

if [ -z "${JWT_SECRET:-}" ] && [ -r "$SECRETS_DIR/jwt_secret" ]; then
    JWT_SECRET="$(cat "$SECRETS_DIR/jwt_secret")"
    export JWT_SECRET
fi

if [ -z "${DATABASE_URL:-}" ] && [ -r "$SECRETS_DIR/postgres_password" ]; then
    DATABASE_URL="postgres://${POSTGRES_USER:-softfern}:$(cat "$SECRETS_DIR/postgres_password")@${POSTGRES_HOST:-postgres}:${POSTGRES_PORT:-5432}/${POSTGRES_DB:-softfern_tasks}"
    export DATABASE_URL
fi

exec /usr/local/bin/softfern-tasks-api "$@"
