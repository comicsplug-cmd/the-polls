# Operations runbook

## Production shape

One Linux VPS runs Caddy, the Next.js server, and Axum. Caddy owns HTTPS and forwards `/api/*` to Axum and other paths to Next.js. SQLite is stored on a local persistent filesystem in WAL mode. Do not place the database on a network filesystem.

`TRUSTED_PROXY_HOPS` must match the number of proxies you actually run in front of the API — `1` for Caddy alone, `2` if a CDN sits in front of Caddy. The rate limiter uses it to decide which `X-Forwarded-For` entry is the client. Set it too low and a caller can spoof its address to escape the limits; set it too high and every visitor collapses into one bucket, which locks the operator out of `admin/login` as soon as one attacker exhausts it.

Run each application service as a dedicated unprivileged account. Keep the API environment file readable only by root and the service account. It contains the Paystack secret (also used to verify the raw-body webhook signature), HMAC keys, admin Argon2 hash, and database URL. Never put secrets in the Next.js environment or build arguments.

`OPEN_POLLS_NOW=true` is the only supported early-launch switch. It ignores `open_at` in both the public poll state and settlement, but still enforces `close_at`, force-close, roster readiness, and every payment launch gate. Set it to `false` to restore the published schedule. The admin overview reports `EARLY OPEN` while it is active.

Set `NEXT_PUBLIC_SITE_URL` to the public HTTPS origin before building the web image. It is not a secret; it is the canonical origin used by metadata, `sitemap.xml`, `robots.txt`, and JSON-LD. A localhost value in production would publish localhost canonicals and suppress useful indexing.

## Monitoring and alerts

- Check `GET /api/health` every minute over HTTPS. It returns `200` with `degraded: true` and a `reasons` list (`stuck_payments`, `refunds_needing_attention`) when something needs attention, and `503` only when the database is unavailable. Alert on `degraded` and on `503`. The endpoint is unauthenticated and deliberately carries no counts, so it says *that* something is wrong, not how much money is involved; the counts are in the reconciliation log line below.
- Use `GET /api/health/ready` as the load-balancer/readiness probe. It returns `503` only when the database is unreachable, so an operational warning never removes a healthy instance from rotation.
- Scrape `GET /api/metrics` (also unauthenticated, aggregate counters only) for `ballots_counted`, `refunds_requested`, `refunds_reissued`, `duplicate_webhooks`, and `rate_limited`. Alert on a flat `ballots_counted` during an open poll and on any rise in `refunds_reissued`.
- The reconciliation worker runs every five minutes. It re-verifies pending payments, checks pending Paystack refund statuses, and re-issues any refund the provider has no record of. It never logs references or payloads.
- `GET /api/metrics` and the log stream are complementary: `TraceLayer` records method, path, status and latency per request, and the span carries the path only — never the query string, which is where Paystack's reference travels.
- Forward application logs to the VPS monitoring service. Alert on health-check `503`, repeated payment reconciliation errors, a non-zero stuck-payment count, or refunds needing attention.
- Keep access logs disabled for `/api/paystack/callback` because the provider reference is a query parameter. Caddy's default is no access log; do not enable request-query logging.
- Add an external HTTPS uptime check for the public site and a webhook delivery alert in Paystack.

## Backups

Use `deploy/backup.sh` with a Restic repository on a separate provider. Restic encrypts repository contents. Store `RESTIC_REPOSITORY` and `RESTIC_PASSWORD_FILE` in root-owned environment/config files outside the app directory. Run nightly and retain 14 daily, 8 weekly, and 12 monthly snapshots.

At least monthly, restore a snapshot to an isolated directory, run `PRAGMA integrity_check`, start the API against the restored copy, and verify health, receipt status, and archived tally. Record the restore date and result. A backup that has not been restored is not verified.

The local SQLite online-backup behavior can be smoke-checked with `python scripts/test_backup_restore.py`; this does not replace restoring an encrypted off-host Restic snapshot on the production VPS.

## Admin credential rotation

`ADMIN_PASSWORD_HASH` is an Argon2 PHC string. Generate a new one with the API binary itself so the plaintext is read from stdin rather than an argument:

```sh
printf 'your-strong-password' | cargo run --manifest-path server/Cargo.toml -- --hash-password
```

Paste the printed string into the root-owned API environment file and restart the API; startup reseeds the admin row from the hash. The command refuses passwords shorter than 16 characters. Admin sign-in allows five attempts per ten minutes per client address, and existing sessions stay valid for up to eight hours.

The admin console does not accept or store Paystack secret keys. On AWS, rotate `PAYSTACK_SECRET_KEY` in Secrets Manager and redeploy the API task; the console only reports whether the configured key is test, live, or missing.

## Payment incident notes

- Do not count from a browser callback or webhook body alone. The API calls Paystack Verify and uses its `paid_at` value inside the atomic settlement transaction.
- Do not copy payer details or raw webhooks into issue trackers or logs.
- A late, duplicate, mismatched, or otherwise uncountable successful payment is sent to Paystack for a full refund. The app does not collect bank details.
- If Paystack reports `needs-attention`, check the refund in Paystack and resolve it there. The app intentionally does not request customer bank details. Use the admin status check after Paystack updates it. The console's retry button is disabled for these rows on purpose; retrying in-app would only re-poll a refund Paystack is holding for manual review.
- A ballot that reaches `refund_pending` but never gets a `refund_reference` means settlement committed and the refund request never left the process (a crash, or a network fault before the POST). The worker re-issues those automatically after ten minutes, and the console shows "Never sent — retry to issue it" with the retry button enabled. Do not issue a refund by hand in Paystack until you have checked that row.
- Paystack refund requests use a stable idempotency reference. Check status before retrying; do not create a second refund while one is pending.
- Paystack fees on the original transaction are not returned. Replenish the refund reserve if needed.

## Privacy schedule

The retention task runs every five minutes. It archives candidate totals and detaches candidate/location links after close plus 60 days. After close plus one year, it deletes payment rows, card locks, old webhook event hashes, expired admin sessions, device/card HMACs, and terms acceptance timestamps. The receipt row remains with its poll, status, and time; aggregate tallies remain in the archive.

`admin_audit` and `privacy_purge_log` are retained indefinitely and are not pruned. Both hold operator actions and purge counts only — no ballot, candidate, location, or payment identifier — so they carry no personal data to expire. If that changes, add them to the retention job in the same commit that starts writing the new field.

