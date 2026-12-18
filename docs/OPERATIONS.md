# Operations runbook

## Production shape

One Linux host runs **one `the-polls` process** (in a container behind Caddy on
EC2, or directly under systemd) with SQLite on a local persistent filesystem in
WAL mode. Caddy owns HTTPS and proxies every path — pages, JSON API, assets,
Paystack webhook/callback and `/admin` — to the single binary on port 8080. Do
not place the database on a network filesystem and do not run more than one
process against it.

`TRUSTED_PROXY_HOPS` must match the number of proxies you actually run in front
of the binary — `1` for Caddy alone, `2` if a CDN sits in front of Caddy. The
rate limiter uses it to decide which `X-Forwarded-For` entry is the client. Set
it too low and a caller can spoof its address to escape the limits; set it too
high and every visitor collapses into one bucket, which locks the operator out
of `admin/login` as soon as one attacker exhausts it.

Run the process as an unprivileged account (the container uses uid 10001). Keep
the environment file readable only by root and the service account: it contains
the Paystack secret (also used to verify the raw-body webhook signature), HMAC
keys, admin Argon2 hash and database URL. Never commit `.env` or paste secrets
into chat.

`OPEN_POLLS_NOW=true` is the only supported early-launch switch. It ignores
`open_at` in both the public poll state and settlement, but still enforces
`close_at`, force-close, roster readiness and every payment launch gate. Set it
to `false` to restore the published schedule. The admin overview reports
`EARLY OPEN` while it is active. The console can toggle it at runtime.

`PUBLIC_BASE_URL` must be the public HTTPS origin in production. It is not a
secret; it supplies canonical URLs, Open Graph metadata, `sitemap.xml`,
`robots.txt` and the Paystack callback URL. A localhost value in production
would publish localhost canonicals and send buyers back to localhost.

## Monitoring and alerts

- Check `GET /api/health` every minute over HTTPS. It returns `200` with
  `degraded: true` and a `reasons` list (`stuck_payments`,
  `refunds_needing_attention`) when something needs attention, and `503` only
  when the database is unavailable. Alert on `degraded` and on `503`. The
  endpoint is unauthenticated and deliberately carries no counts, so it says
  *that* something is wrong, not how much money is involved; the counts are in
  the reconciliation log line.
- Use `GET /api/health/ready` as the load-balancer/container readiness probe.
  It returns `503` only when the database is unreachable, so an operational
  warning never removes a healthy instance from rotation.
- Scrape `GET /api/metrics` (also unauthenticated, aggregate counters only) for
  `ballots_counted`, `refunds_requested`, `refunds_reissued`,
  `duplicate_webhooks` and `rate_limited`. Alert on a flat `ballots_counted`
  during an open poll and on any rise in `refunds_reissued`.
- The reconciliation worker runs every five minutes. It re-verifies pending
  payments, checks pending Paystack refund statuses, and re-issues any refund
  the provider has no record of. It never logs references or payloads.
- `TraceLayer` records method, path, status and latency per request, and the
  span carries the path only — never the query string, which is where
  Paystack's private reference travels.
- Forward container/host logs to your monitoring service. Alert on health-check
  `503`, repeated payment reconciliation errors, a non-zero stuck-payment count,
  or refunds needing attention.
- Keep access logs disabled for `/api/paystack/callback` because the provider
  reference is a query parameter. The shipped Caddyfile has no access log; do
  not enable query-string logging.
- Add an external HTTPS uptime check for the public site and a webhook delivery
  alert in Paystack.

## Backups

`the-polls --backup <dest.sqlite>` performs SQLite `VACUUM INTO` against the
live database and runs `PRAGMA integrity_check` on the copy. It creates parent
directories and refuses to overwrite an existing file.

[`scripts/backup.sh`](../scripts/backup.sh) wraps it: it writes a timestamped
file, optionally uploads it to S3 with `aws s3 cp`, and deletes local files
older than `RETENTION_DAYS`. It works in two modes:

- **Host binary / systemd:** `THE_POLLS_BIN=/usr/local/bin/the-polls`,
  `THE_POLLS_ENV=/etc/the-polls/the-polls.env`, `BACKUP_DIR` (default
  `/var/lib/the-polls/backups`), optional `BACKUP_BUCKET`. Installed with
  `deploy/the-polls-backup.service` + `deploy/the-polls-backup.timer`.
- **Docker Compose on EC2:** set `COMPOSE_FILE=/opt/the-polls/docker-compose.prod.yml`;
  the script runs `the-polls --backup /data/backups/<name>` inside the `app`
  container, which writes through the `/data` bind mount to the EBS volume.
  Installed with `deploy/the-polls-backup-docker.service` (same timer).

On AWS the S3 bucket is private, versioned, encrypted and expires objects after
`BackupRetentionDays`. The instance role grants only bucket list plus object
put/get/delete. See [`AWS-DEPLOY.md`](AWS-DEPLOY.md#4-backups) for setup and the
restore drill.

At least monthly, restore a backup to an isolated directory or stopped
instance, verify `PRAGMA integrity_check`, start the binary against the copy,
and verify health, receipt status and an archived tally. Record the restore
date and result. A backup that has not been restored is not verified. The
backup path is also covered by the store test
`backup_writes_a_consistent_restorable_copy`.

## Admin credential rotation

`ADMIN_PASSWORD_HASH` is an Argon2 PHC string. Generate a new one with the
binary itself so the plaintext is read from stdin rather than an argument:

```sh
printf 'your-strong-password' | the-polls --hash-password
# in Docker:
printf 'your-strong-password' | docker compose -f docker-compose.prod.yml run --rm -T app the-polls --hash-password
```

Paste the printed string into the environment file and restart the process;
startup reseeds the bootstrap admin row from the hash without re-enabling a
disabled account. The command refuses passwords shorter than 16 characters.
Admin sign-in allows five attempts per ten minutes per client address, and
sessions stay valid for up to eight hours. Additional admin accounts are
created in the console, stored as Argon2 hashes, and disabling one ends its
live sessions immediately. Nobody can disable their own account or the last
active admin.

The admin console does not accept or store Paystack secret keys or HMAC keys.
Rotate them in the deployment environment and restart; the console only reports
whether the configured Paystack key is test, live, unknown or missing.

## Payment incident notes

- Do not count from a browser callback or webhook body alone. The binary calls
  Paystack Verify and uses its `paid_at` value inside the atomic settlement
  transaction.
- Do not copy payer details or raw webhooks into issue trackers or logs.
- A late, duplicate, mismatched or otherwise uncountable successful payment is
  sent to Paystack for a full refund. The app does not collect bank details.
- If Paystack reports `needs-attention`, check the refund in Paystack and
  resolve it there. The app intentionally does not request customer bank
  details. Use the admin status check after Paystack updates it. The console's
  retry button is disabled for these rows on purpose; retrying in-app would
  only re-poll a refund Paystack is holding for manual review.
- A ballot that reaches `refund_pending` but never gets a `refund_reference`
  means settlement committed and the refund request never left the process (a
  crash, or a network fault before the POST). The worker re-issues those
  automatically after ten minutes, and the console shows "Never sent — retry to
  issue it" with the retry button enabled. Do not issue a refund by hand in
  Paystack until you have checked that row.
- Paystack refund requests use a stable idempotency reference. Check status
  before retrying; do not create a second refund while one is pending.
- Paystack fees on the original transaction are not returned. Replenish the
  refund reserve if needed.
- When the store itself fails, admin pages and public pages return `500` with a
  clear store-fault message instead of an empty queue or a misleading "not
  found". During an incident, trust that message and check `/data`, disk space
  and container health before assuming there is no work.

## Privacy schedule

The retention task runs every five minutes. It archives candidate totals and
detaches candidate/location links after close plus 60 days. After close plus
one year it deletes payment rows, card locks, old webhook event hashes, expired
admin sessions, device/card HMACs and terms-acceptance timestamps. The receipt
row remains with its poll, status and time; aggregate tallies remain in the
archive.

`admin_audit` and `privacy_purge_log` are retained indefinitely and are not
pruned. Both hold operator actions and purge counts only — no ballot,
candidate, location or payment identifier — so they carry no personal data to
expire. If that changes, add them to the retention job in the same commit that
starts writing the new field.

## Disk and capacity

The SQLite database, WAL and backups live on `/data`. A 20 GiB gp3 volume is
ample for a single poll window, but watch `df -h /data` and the
`stuck_payments`/`refunds_needing_attention` health reasons. If the disk fills,
SQLite writes fail and settlement stops; take a backup, move old local backups
to S3, or grow the EBS volume and the filesystem (`growpart` + `resize2fs` on
the instance).
