# Deploying The Polls on AWS

The production shape is deliberately small: **one EC2 instance, one container,
one SQLite file**.

```
                    Internet
                       │  :80 / :443
              ┌────────▼─────────┐
              │   Elastic IP     │
              └────────┬─────────┘
                       │
              ┌────────▼─────────┐
              │ Caddy (HTTPS)    │  automatic certificate for POLL_DOMAIN
              └────────┬─────────┘
                       │  app:8080
              ┌────────▼─────────┐        ┌──────────────────────┐
              │ the-polls binary │───────▶│ S3 backup bucket     │ nightly
              │ pages+API+admin  │        │ (private, versioned) │
              └────────┬─────────┘        └──────────────────────┘
                       │ /data (bind mount)
              ┌────────▼─────────┐
              │ EBS gp3 volume   │  polls.sqlite + backups/
              │ encrypted        │
              └──────────────────┘
```

[`deploy/aws/cloudformation.yml`](../deploy/aws/cloudformation.yml) creates:

- a dedicated VPC with one public subnet and an internet gateway;
- one EC2 instance (Amazon Linux 2023, Docker and the Compose plugin installed
  at boot, 2 GB swap created so a release build fits on a 2 GB instance);
- an encrypted **gp3 EBS volume** mounted at `/data` (retained if the stack is
  deleted);
- an **Elastic IP** associated with the instance;
- a security group allowing only TCP 80 and 443 from the internet — there is no
  SSH port; shell access is through **SSM Session Manager**;
- an IAM role with `AmazonSSMManagedInstanceCore` and permission to write to
  the backup bucket;
- a private, versioned, encrypted **S3 backup bucket** with lifecycle expiry.

## Prerequisites

- AWS CLI v2 configured with an account you administer.
- Permission to create VPC, EC2, EBS, EIP, S3, IAM, SSM and CloudFormation
  resources.
- A domain whose DNS you control (for Caddy's automatic HTTPS).
- Admin access to the repository on Codeberg (or a fork you control).

Examples below use region `eu-north-1` and stack name `the-polls`; change them
consistently if you prefer another region.

## 1. Deploy the stack

```sh
aws cloudformation deploy \
  --stack-name the-polls \
  --template-file deploy/aws/cloudformation.yml \
  --capabilities CAPABILITY_IAM \
  --region eu-north-1 \
  --parameter-overrides ProjectName=the-polls InstanceType=t3.small
```

Useful parameters: `InstanceType` (`t3.small`, `t3.medium`, `t3.large`,
`m6i.large`), `DataVolumeSizeGiB` (default 20), `BackupRetentionDays` (default
35), `VpcCidr`, `SubnetCidr`.

Read the outputs:

```sh
aws cloudformation describe-stacks \
  --stack-name the-polls --region eu-north-1 \
  --query "Stacks[0].Outputs" --output table
```

You need `InstanceId`, `PublicIp` and `BackupBucketName`.

> The first boot formats the EBS volume and installs Docker; wait a minute or
> two until the instance shows as managed in Systems Manager before connecting.

## 2. Point DNS at the Elastic IP

Create `A` records for the apex hostname (for example `polls.example.com`) and
its `www` alias, both with the `PublicIp` value. Caddy cannot obtain a
certificate until the names resolve to this host.

## 3. Prepare the host

Connect without SSH keys or open ports:

```sh
aws ssm start-session --target <InstanceId> --region eu-north-1
```

Inside the session:

```sh
sudo -i
git clone https://codeberg.org/comicsplug-cmd/the-polls.git /opt/the-polls
cd /opt/the-polls
cp .env.example .env
chmod 600 .env
```

Build the image once so the binary can generate the Argon2 admin hash (the
plaintext is read from stdin, never an argument):

```sh
docker compose -f docker-compose.prod.yml build app
printf 'a-strong-16-plus-character-password' \
  | docker compose -f docker-compose.prod.yml run --rm -T app the-polls --hash-password
```

Generate the three HMAC keys:

```sh
for name in DEVICE_FINGERPRINT_HMAC_KEY CARD_FINGERPRINT_HMAC_KEY VOTE_CODE_HMAC_KEY; do
  printf '%s=%s\n' "$name" "$(openssl rand -hex 32)"
done
openssl rand -hex 32   # ADMIN_SESSION_HMAC_KEY
```

Edit `/opt/the-polls/.env` and set at least:

```dotenv
POLL_DOMAIN=polls.example.com
PUBLIC_BASE_URL=https://polls.example.com
PAYSTACK_SECRET_KEY=sk_live_...
DEVICE_FINGERPRINT_HMAC_KEY=...
CARD_FINGERPRINT_HMAC_KEY=...
VOTE_CODE_HMAC_KEY=...
ADMIN_PASSWORD_HASH=$argon2id$...
ADMIN_SESSION_HMAC_KEY=...
COOKIE_SECURE=true
TRUSTED_PROXY_HOPS=1
```

`DATABASE_URL` and `API_BIND` are overridden by `docker-compose.prod.yml`
(`sqlite:///data/polls.sqlite?mode=rwc`, `0.0.0.0:8080`). Keep the launch-gate
flags `false` and `PAID_POLLING_ENABLED=false` until the checklist in
[`LAUNCH-CHECKLIST.md`](LAUNCH-CHECKLIST.md) is signed off; the admin console
can toggle them later and records each change in the audit trail.

Start the stack:

```sh
docker compose -f docker-compose.prod.yml up -d
docker compose -f docker-compose.prod.yml ps
curl -fsS https://polls.example.com/api/health
```

Caddy obtains and renews the TLS certificate automatically. If DNS was not
ready when Caddy first started, it retries on its own; check
`docker compose -f docker-compose.prod.yml logs caddy`.

### Why a bind mount, not a named volume

`docker-compose.prod.yml` mounts `/data:/data` from the host. `/data` is the
EBS volume formatted at boot. A named Docker volume would live on the
instance's root disk and would be lost if the instance were replaced. Do not
change this mount.

### Why one container

SQLite is a single-writer database. Run exactly one `app` container; do not
scale the service horizontally or add a second instance against the same
volume. The in-process rate limiter also assumes one process.

## 4. Backups

The stack's S3 bucket is private, versioned, encrypted with SSE-S3, and expires
objects after `BackupRetentionDays`. The instance role can write to it.

`scripts/backup.sh` runs `the-polls --backup` (SQLite `VACUUM INTO` followed by
`PRAGMA integrity_check`), uploads the file with `aws s3 cp`, and prunes local
copies older than the retention window. The `--backup` subcommand also creates
parent directories and refuses to overwrite an existing file.

On the instance (install the AWS CLI if it is not already present):

```sh
dnf install -y awscli || true
mkdir -p /etc/the-polls
cat > /etc/the-polls/backup.env <<'EOF'
BACKUP_BUCKET=<BackupBucketName output>
RETENTION_DAYS=35
EOF
chmod 600 /etc/the-polls/backup.env

install -m 644 /opt/the-polls/deploy/the-polls-backup-docker.service /etc/systemd/system/the-polls-backup.service
install -m 644 /opt/the-polls/deploy/the-polls-backup.timer /etc/systemd/system/the-polls-backup.timer
systemctl daemon-reload
systemctl enable --now the-polls-backup.timer
systemctl start the-polls-backup.service   # run one backup now
journalctl -u the-polls-backup.service -n 20 --no-pager
```

The timer runs daily at 02:15 UTC with up to five minutes of jitter. Verify the
first upload:

```sh
aws s3 ls "s3://<BackupBucketName>/polls/"
```

### Restore drill

A backup that has not been restored is not verified. At least monthly, restore
the newest object into a scratch directory or a stopped instance and check
health and receipt/tally pages:

```sh
aws s3 cp "s3://<BackupBucketName>/polls/polls-<stamp>.sqlite" /data/restore.sqlite
docker compose -f /opt/the-polls/docker-compose.prod.yml stop app
cp /data/polls.sqlite "/data/polls.sqlite.pre-restore-$(date -u +%Y%m%dT%H%M%SZ)"
rm -f /data/polls.sqlite-wal /data/polls.sqlite-shm
cp /data/restore.sqlite /data/polls.sqlite
chown 10001:10001 /data/polls.sqlite
docker compose -f /opt/the-polls/docker-compose.prod.yml start app
curl -fsS http://127.0.0.1:8080/api/health/ready
```

Then check `/api/health`, an archived tally, and a known receipt. Record the
date and result in the operations log. Restore the pre-restore copy if anything
is wrong.

## 5. Updating the application

```sh
cd /opt/the-polls
git pull --ff-only
docker compose -f docker-compose.prod.yml up -d --build
docker compose -f docker-compose.prod.yml ps
curl -fsS https://polls.example.com/api/health
```

Take a backup first (`systemctl start the-polls-backup.service`). Migrations run
automatically at startup and are additive. Never run two `app` containers
during a rolling restart; `docker compose up -d` replaces the single container.

## Alternative: systemd without Docker

For a host that already has Rust or receives a release binary, the same binary
can run directly under systemd:

1. Build `cargo build --release -p polls-web` and install
   `target/release/the-polls` to `/usr/local/bin/the-polls`.
2. Create a `polls` system user, `/opt/the-polls`, `/var/lib/the-polls` and
   `/etc/the-polls/the-polls.env` (mode 0600, `DATABASE_URL` pointing at
   `/var/lib/the-polls/polls.sqlite`, `API_BIND=127.0.0.1:8080`).
3. Install [`deploy/the-polls.service`](../deploy/the-polls.service) and
   [`deploy/Caddyfile`](../deploy/Caddyfile) (set `APP_UPSTREAM=127.0.0.1:8080`).
4. For backups, install [`deploy/the-polls-backup.service`](../deploy/the-polls-backup.service)
   and the timer, with `/etc/the-polls/backup.env` containing
   `THE_POLLS_ENV=/etc/the-polls/the-polls.env`, `BACKUP_BUCKET=...` and
   `BACKUP_DIR=/var/lib/the-polls/backups`.

## Teardown and retention

Deleting the CloudFormation stack removes the instance and network, but the EBS
volume and S3 bucket are created with `DeletionPolicy: Retain` so ballot data
and backups survive accidental stack deletion. Delete them manually only after
you have exported or destroyed what you need.

## Troubleshooting

| Symptom | Check |
|---|---|
| Caddy cannot get a certificate | DNS `A` record points at `PublicIp`; ports 80/443 open in the security group; `docker compose -f docker-compose.prod.yml logs caddy` |
| `app` restarts in a loop | `docker compose -f docker-compose.prod.yml logs app`; usually a missing secret or invalid `PUBLIC_BASE_URL` |
| `502` from Caddy | `curl -fsS http://127.0.0.1:8080/api/health/ready` on the host; container health |
| `503` from `/api/health` | Database file missing or `/data` not mounted; check `mount | grep /data` and ownership `10001:10001` |
| Backup upload fails | Instance role has S3 permission; `aws s3 ls`; `journalctl -u the-polls-backup.service` |
| Locked out of admin | Five failed attempts per ten minutes per client IP; wait or restart is not required; check `TRUSTED_PROXY_HOPS=1` |
