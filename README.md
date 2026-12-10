# The Polls

A mobile-first Nigerian mock-poll application built with Next.js, Axum, SQLx, and SQLite. The scheduled public window is 26 December 2026 through 4 January 2027 (WAT), but `OPEN_POLLS_NOW=true` can open a live poll early. Paid polling must still satisfy the legal, roster, payment, operations, and domain gates before it accepts real money.

## Local development

Prerequisites: Rust stable, Node.js 20+, and npm.

1. Copy `.env.example` to `.env`. Leave payment keys blank for preview. Never paste real keys into source control or command history.
2. Start the API from the repository root so it reads `.env`:

   ```powershell
   cargo run --manifest-path server/Cargo.toml
   ```

3. Start the web app in another terminal:

   ```powershell
   cd web
   $env:API_SERVER_BASE = "http://127.0.0.1:8080/api"
   npm install
   npm run dev
   ```

The preview has election pages and sample tallies; paid checkout stays unavailable until explicitly enabled and configured. Any credential shared in chat should be treated as exposed and replaced before integration. The Paystack secret belongs only in the API process environment.

Set `NEXT_PUBLIC_SITE_URL` to the public HTTPS origin before a production build. It supplies the canonical URL used by page metadata, `sitemap.xml`, `robots.txt`, and JSON-LD; leaving it at the localhost fallback will publish localhost canonicals.

## Deploy (AWS only)

Three supported AWS paths, from least to most control. All of them keep the
SQLite database on a persistent volume: recreating the container without that
volume loses every ballot.

### 1. Docker Compose on EC2 (recommended)

Prerequisites: an AWS account with EC2 access, a DNS record pointing at the
instance, and ports 80/443 open.

1. Provision a `t3.small` (2 GB RAM is enough to pull images; compiling the API
   on the box needs about 4 GB, so add swap if you build there), install Docker
   and the compose plugin, and clone this repository.
2. Copy `.env.example` to `.env` on the instance and fill it in. It is read by
   both containers and must be readable only by root and the service account.
3. Point your domain's `A` record at the instance, then start the stack. **The
   `tls` profile is required** — Caddy sits behind it, and without the flag
   nothing is published on 80/443:

```sh
docker compose -f docker-compose.prod.yml --profile tls up -d
```

Images are pulled from `ghcr.io/<owner>/<repo>` when published; set
`BUILD_FROM_SOURCE=true` to compile on the instance instead.

The SQLite database lives in the `polls-data` volume at `/data/polls.sqlite`.
Back it up with the procedure in `docs/OPERATIONS.md`.

### 2. ECS Fargate + EFS

`deploy/aws/cloudformation.yml` runs the API and web app as two ECS Fargate
services behind one Application Load Balancer, with the SQLite database on a
persistent EFS volume and images in ECR. `.github/workflows/aws-deploy.yml`
builds, pushes and deploys from GitHub on every push to `main` (no local build).
See [`docs/AWS-DEPLOY.md`](docs/AWS-DEPLOY.md) for the one-time OIDC, secret,
TLS and first-deploy steps.

### 3. systemd on an EC2 instance

`deploy/the-polls-api.service`, `deploy/the-polls-web.service` and
`deploy/Caddyfile` run the release build directly on an instance without
Docker. `docs/OPERATIONS.md` covers hardening, backup and incident steps. The
Caddyfile reads `API_UPSTREAM` and `WEB_UPSTREAM` and defaults to localhost.

## Components

- `server/`: Axum API, SQLite migrations, Paystack verification/refunds, receipt and admin endpoints.
- `web/`: server-rendered Next.js public site and small client islands for voting and admin operations.
- `data/seed/elections.json`: roster seed. The file is a starting reference only; it must be checked against the current official INEC lists and QA signed off before launch. The sample governorship race is explicitly marked pending QA.
- `deploy/`: Caddy and systemd examples for a single Linux VPS.

## Endpoints worth knowing

| Path | Purpose |
|---|---|
| `GET /api/health` | Unauthenticated. `degraded` plus a `reasons` list; `503` only when the database is down. |
| `GET /api/health/ready` | Load-balancer probe. |
| `GET /api/metrics` | Aggregate counters: ballots counted, refunds requested/re-issued, duplicate webhooks, rate-limit rejections. |
| `GET /api/tallies` | Every poll's tally in one response, keyed by slug. The home page polls this once instead of once per poll. |

## Payment behavior

The product price is ₦100 (10,000 kobo). For card, Paystack hosted checkout is used with the dashboard fee pass-through setting; enable paid mode only after card, international card, and transfer totals have been rehearsed. Pay with Transfer uses a one-time Paystack charge account with a one-hour expiry. The code computes a conservative transfer gross-up and displays it before the customer continues. Do not use Dedicated Virtual Accounts.

Paystack transaction verification is authoritative. A ballot is counted only after verification of a successful NGN payment for at least the base product amount, and `paid_at` is checked against the poll cutoff inside the settlement transaction. Late, duplicate, mismatched, or otherwise uncountable successful transactions are sent for a full refund of the actual paid amount; the UI does not call the refund complete until Paystack reports it processed. Paystack's original processing fee is not returned, so maintain a refund reserve.

Settlement takes an exclusive, two-minute claim on a ballot before calling Paystack Verify. That is what stops a webhook, a browser callback, and the reconciliation worker from settling the same payment twice. A refund is only requested by the worker that won the claim.

### Ballot identity

Every ballot has two identifiers:

- A **receipt ID** (`pr_` plus 128 random bits) created at checkout so a transfer payer can watch the payment land.
- A **ballot code** (`TP26-XXXXXXXX-XXXXXXXX`) derived with HMAC from the verified Paystack transaction id and the election id. It is created only when Paystack confirms success. It is one-way, election-scoped, and never reveals the candidate or the private payment reference.

`/find` resolves either identifier. Public receipts stay candidate-blind: they show the poll, the status, and the time, never the choice or the payment reference.

Receipts are candidate-blind. Candidate and location links are detached 60 days after close. Restricted transaction support references are retained up to one year, then purged while aggregate results and public receipt status remain.

## Test-mode rehearsal

The full loop can be exercised without a live account:

1. Put a Paystack **test** secret in `.env` (`sk_test_…`).
2. Set `PAID_POLLING_ENABLED=true`, `PAYSTACK_FEE_PASS_THROUGH_CONFIRMED=true`, `DEMO_MODE=true`, and the two HMAC keys.
3. Start both processes and open a poll.

`DEMO_MODE` refuses to work with an `sk_live_` key and is visibly labelled across the site. It bypasses roster and schedule gates so the rehearsal is possible before launch. Live mode still requires every launch gate in `Config::launch_gates_complete`.

### Early opening

`OPEN_POLLS_NOW=true` ignores the scheduled `open_at` date so a live poll can start ahead of its published window. It does **not** bypass `close_at`, an operator force-close, the roster gate, or any launch gate. Set it back to `false` to restore the schedule. The admin overview shows an `EARLY OPEN` chip while it is active.

### Admin access

Set `ADMIN_USERNAME`, `ADMIN_SESSION_HMAC_KEY`, and `ADMIN_PASSWORD_HASH`. Generate the hash with the server itself so the plaintext never enters shell history or the process list:

```sh
printf 'your-strong-password' | cargo run --manifest-path server/Cargo.toml -- --hash-password
```

The command rejects passwords shorter than 16 characters and prints the Argon2 PHC string to paste into `ADMIN_PASSWORD_HASH`. Restarting the API reseeds the admin row from that hash. Sign-in is rate limited to five attempts per ten minutes per client address.

From the console itself, a signed-in admin can create further admin accounts (stored as Argon2 hashes in the database, never shown), disable or re-enable accounts — disabling ends live sessions immediately, and nobody can disable their own account or the last active one — and toggle the operational switches: paid polling, test mode, early open, fee pass-through, and each launch sign-off. Console toggles are stored in `admin_settings` and override the environment defaults listed above; every change is written to the audit trail against the admin who made it. Secrets never move into the console: the Paystack key, HMAC keys, session key and bootstrap hash stay in the deployment environment (AWS Secrets Manager), so a toggle alone cannot enable live checkout without a live secret, HTTPS URLs and the secure cookie already configured.

## Launch gates

Paid polling is intentionally disabled by default. The API also requires each gate below to be set true, published non-draft terms, and a server secret beginning `sk_live_` before any race can open or accept checkout: legal review, Paystack live approval, official candidate roster verification, payment/refund rehearsals, permanent domain, backup and restore verification, refund reserve, and admin controls. The gate switches are operational attestations, not substitutes for completing the checklist. If any gate misses the freeze date, move the entire poll window and publish the new dates before payments begin. Consult `docs/LAUNCH-CHECKLIST.md`.

