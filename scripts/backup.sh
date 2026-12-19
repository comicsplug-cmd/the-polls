#!/usr/bin/env bash

set -euo pipefail

if [ -n "${THE_POLLS_ENV:-}" ] && [ -f "${THE_POLLS_ENV}" ]; then
  set -a
  . "${THE_POLLS_ENV}"
  set +a
fi

BIN="${THE_POLLS_BIN:-/usr/local/bin/the-polls}"
if [ -n "${COMPOSE_FILE:-}" ]; then
  BACKUP_DIR="/data/backups"
else
  BACKUP_DIR="${BACKUP_DIR:-/var/lib/the-polls/backups}"
fi
RETENTION_DAYS="${RETENTION_DAYS:-35}"
BACKUP_PREFIX="${BACKUP_PREFIX:-polls/}"
stamp="$(date -u +%Y%m%dT%H%M%SZ)"
name="polls-${stamp}.sqlite"

mkdir -p "${BACKUP_DIR}"
dest="${BACKUP_DIR}/${name}"

if [ -n "${COMPOSE_FILE:-}" ]; then
  docker compose -f "${COMPOSE_FILE}" exec -T app \
    the-polls --backup "/data/backups/${name}"
else
  "${BIN}" --backup "${dest}"
fi

if [ -n "${BACKUP_BUCKET:-}" ]; then
  command -v aws >/dev/null 2>&1 || {
    echo "backup.sh: BACKUP_BUCKET is set but the AWS CLI is not installed" >&2
    exit 1
  }
  aws s3 cp "${dest}" "s3://${BACKUP_BUCKET}/${BACKUP_PREFIX}${name}" --only-show-errors
  echo "backup.sh: uploaded s3://${BACKUP_BUCKET}/${BACKUP_PREFIX}${name}"
fi

find "${BACKUP_DIR}" -maxdepth 1 -type f -name 'polls-*.sqlite' -mtime +"${RETENTION_DAYS}" -delete

echo "backup.sh: wrote ${dest} (${RETENTION_DAYS}-day local retention)"
