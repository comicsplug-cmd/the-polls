#!/usr/bin/env bash
# Nightly database backup for The Polls.
#
# Runs `the-polls --backup <dest>` (SQLite VACUUM INTO + PRAGMA integrity_check),
# optionally uploads the copy to S3, then prunes local backups older than the
# retention window.
#
# Environment:
#   THE_POLLS_BIN     path to the binary (default: /usr/local/bin/the-polls)
#   THE_POLLS_ENV     optional env file to source for DATABASE_URL (e.g. /etc/the-polls/the-polls.env)
#   BACKUP_DIR        local directory for backup files (default: /var/lib/the-polls/backups)
#   BACKUP_BUCKET     optional S3 bucket name; when set, uploads with `aws s3 cp`
#   BACKUP_PREFIX     S3 key prefix (default: polls/)
#   RETENTION_DAYS    delete local backups older than this many days (default: 35)
#   COMPOSE_FILE      when set, run the backup inside the compose `app`
#                     container instead of calling a host binary. The host
#                     /data directory must be the bind mount used by
#                     docker-compose.prod.yml, so files appear in BACKUP_DIR.
#
# Exit status is non-zero if the backup, integrity check, or upload fails.

set -euo pipefail

if [ -n "${THE_POLLS_ENV:-}" ] && [ -f "${THE_POLLS_ENV}" ]; then
  set -a
  # shellcheck disable=SC1090
  . "${THE_POLLS_ENV}"
  set +a
fi

BIN="${THE_POLLS_BIN:-/usr/local/bin/the-polls}"
if [ -n "${COMPOSE_FILE:-}" ]; then
  # docker-compose.prod.yml bind-mounts host /data to container /data.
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
  # The prod compose binds host /data into the container at /data.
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

# Keep the newest copy per day beyond the retention window is handled by S3
# lifecycle for uploaded copies; locally we simply drop old files.
find "${BACKUP_DIR}" -maxdepth 1 -type f -name 'polls-*.sqlite' -mtime +"${RETENTION_DAYS}" -delete

echo "backup.sh: wrote ${dest} (${RETENTION_DAYS}-day local retention)"
