#!/usr/bin/env bash
# Set the operations-console username and password yourself.
#
# The API reads both from the Secrets Manager secret that the stack already
# uses, so this changes your credentials without touching the template. It then
# forces a new ECS deployment so the running task picks them up.
#
# Usage:
#   ./scripts/set-admin-credentials.sh              # interactive
#   ./scripts/set-admin-credentials.sh --user me    # preset the username
#
# Requirements: aws CLI authenticated, cargo (for the password hash).
set -euo pipefail

REGION="${AWS_REGION:-eu-north-1}"
SECRET_ID="${ADMIN_SECRET_ID:-the-polls/app}"
CLUSTER="${ADMIN_CLUSTER:-the-polls}"
SERVICE="${ADMIN_SERVICE:-the-polls-api}"
ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"

USERNAME=""
while [ $# -gt 0 ]; do
  case "$1" in
    --user) USERNAME="${2:-}"; shift 2 ;;
    -h|--help) sed -n '2,12p' "$0"; exit 0 ;;
    *) echo "Unknown argument: $1" >&2; exit 2 ;;
  esac
done

if [ -z "$USERNAME" ]; then
  printf 'Console username: '
  read -r USERNAME
fi
[ -n "$USERNAME" ] || { echo "Username cannot be empty." >&2; exit 2; }

# -s keeps the password off the screen and out of shell history.
printf 'New password (min 16 characters): '
read -rs PASSWORD
printf '\n'
printf 'Repeat password: '
read -rs CONFIRM
printf '\n'

if [ "${#PASSWORD}" -lt 16 ]; then
  echo "Refusing: password must be at least 16 characters." >&2
  exit 2
fi
if [ "$PASSWORD" != "$CONFIRM" ]; then
  echo "Refusing: the two passwords do not match." >&2
  exit 2
fi

echo "Hashing the password with the API binary..."
BIN="$ROOT/server/target/release/the-polls-api"
if [ -x "$BIN" ]; then
  HASH=$(printf '%s' "$PASSWORD" | "$BIN" --hash-password)
else
  HASH=$(printf '%s' "$PASSWORD" | cargo run --quiet --manifest-path "$ROOT/server/Cargo.toml" -- --hash-password)
fi
unset PASSWORD CONFIRM

case "$HASH" in
  '$argon2'*) ;;
  *) echo "Refusing: the hasher did not return an Argon2 string." >&2; exit 3 ;;
esac

echo "Updating $SECRET_ID in $REGION..."
export MSYS_NO_PATHCONV=1
TMP=$(mktemp)
trap 'rm -f "$TMP"' EXIT

AWS_HASH="$HASH" AWS_USER="$USERNAME" SECRET_ID_ARG="$SECRET_ID" REGION_ARG="$REGION" node -e '
const { execSync } = require("child_process");
const fs = require("fs");
const out = process.argv[1];
const raw = execSync(`aws secretsmanager get-secret-value --secret-id ${process.env.SECRET_ID_ARG} --region ${process.env.REGION_ARG} --query SecretString --output text`, { encoding: "utf8" });
const obj = JSON.parse(raw);
obj.ADMIN_USERNAME = process.env.AWS_USER;
obj.ADMIN_PASSWORD_HASH = process.env.AWS_HASH;
fs.writeFileSync(out, JSON.stringify(obj));
console.log("secret keys: " + Object.keys(obj).join(", "));
' "$TMP"

aws secretsmanager put-secret-value --secret-id "$SECRET_ID" --region "$REGION" \
  --secret-string "file://$TMP" --query 'VersionId' --output text >/dev/null
unset HASH

echo "Forcing a new deployment so the task reloads the secret..."
aws ecs update-service --cluster "$CLUSTER" --service "$SERVICE" --region "$REGION" \
  --force-new-deployment --query 'service.serviceName' --output text >/dev/null

echo
echo "Done. Sign in at https://<your-domain>/admin with the username you just set."
echo "The new task takes about a minute to become healthy."
