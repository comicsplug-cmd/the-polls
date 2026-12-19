# The Polls

A paid Nigerian mock-poll application, rewritten as a **single safe-Rust binary**:
Axum + SQLite (bundled) + server-rendered Maud pages, with the stylesheet,
JavaScript, seed roster and migrations embedded at compile time. No Node.js, no
separate API/web processes, no `unsafe` code.

The scheduled public window is **26 December 2026 – 4 January 2027 (WAT)**.
Paid polling stays locked until the legal, roster, payment, operations and
domain gates in [`docs/LAUNCH-CHECKLIST.md`](docs/LAUNCH-CHECKLIST.md) are signed
off. `OPEN_POLLS_NOW=true` or the admin console can open a poll early once
checkout is ready.

## Quick start (local)

Prerequisites: Rust 1.94+ (edition 2024).

```sh
cp .env.example .env
# Edit .env: set HMAC keys, admin password hash, and optionally a Paystack test key.
set -a; . ./.env; set +a
cargo run -p polls-web
```

Open <http://127.0.0.1:8080>. With no Paystack key the site runs in preview:
pages, tallies, receipts and the API work, checkout stays locked.

Generate the admin password hash with the binary itself so the plaintext never
enters shell history or the process list:

```sh
printf 'your-strong-password' | cargo run -p polls-web -- --hash-password
```

The command refuses passwords shorter than 16 characters and prints an Argon2
PHC string for `ADMIN_PASSWORD_HASH`. Sign in at `/admin` (rate limited to five
attempts per ten minutes per client address).

### Test-mode rehearsal

1. Put a Paystack **test** secret in `.env` (`sk_test_…`).
2. Set `PAID_POLLING_ENABLED=true`, `PAYSTACK_FEE_PASS_THROUGH_CONFIRMED=true`,
   `DEMO_MODE=true`, and the HMAC keys.
3. Start the binary and open a poll.

`DEMO_MODE` refuses to work with an `sk_live_` key and is visibly labelled across
the site. It bypasses roster and schedule gates so the full ballot → payment →
receipt loop can be rehearsed before launch. Live mode still requires every
launch gate in `Config::launch_gates_complete`.

## Docker

```sh
cp .env.example .env     # fill in values
docker compose up -d --build
# open http://127.0.0.1:8080
```

The `Dockerfile` is a multi-stage build (`rust:1.94-bookworm` → minimal
`debian:bookworm-slim` runtime, non-root uid 10001, healthcheck on
`/api/health/ready`). The database lives in the `polls-data` volume at
`/data/polls.sqlite`.

For local HTTPS through Caddy, set `POLL_DOMAIN` and `PUBLIC_BASE_URL` and run
`docker compose --profile tls up -d --build`. Production on AWS EC2 uses
[`docker-compose.prod.yml`](docker-compose.prod.yml), where Caddy is always
enabled and the host's EBS volume is bind-mounted at `/data`.

## Deploy on AWS

One EC2 instance runs the single container behind Caddy with an Elastic IP,
SQLite on an encrypted EBS volume, SSM Session Manager access (no SSH port),
and nightly backups to a private S3 bucket.

1. Deploy [`deploy/aws/cloudformation.yml`](deploy/aws/cloudformation.yml) with
   the AWS CLI (creates VPC, EC2, EBS, EIP, IAM/SSM role, S3 backup bucket).
2. Connect through SSM, clone this repository to `/opt/the-polls`, create
   `.env`, and start `docker compose -f docker-compose.prod.yml up -d --build`.
3. Point your domain's `A` record at the Elastic IP; Caddy obtains and renews
   the certificate automatically.

Full walkthrough, secret handling, DNS/TLS, backups and updates:
[`docs/AWS-DEPLOY.md`](docs/AWS-DEPLOY.md). Day-two operations:
[`docs/OPERATIONS.md`](docs/OPERATIONS.md).

## Layout

```
the-polls/
├── Cargo.toml               # workspace; default member polls-web
├── Dockerfile               # multi-stage single-binary image
├── docker-compose.yml       # local stack (+ optional Caddy tls profile)
├── docker-compose.prod.yml  # EC2 production stack (app + Caddy, /data bind)
├── crates/
│   ├── polls-core/          # pure domain, config, crypto, money, rate limiter
│   ├── polls-store/         # SQLite schema, migrations, repositories, backup
│   ├── polls-service/       # Paystack, vote, settlement, refunds, workers, admin
│   └── polls-web/           # Axum binary, Maud components, assets, routes
├── data/seed/elections.json # embedded election roster seed
├── deploy/
│   ├── Caddyfile            # HTTPS reverse proxy to app:8080
│   ├── aws/                 # CloudFormation template + notes
│   ├── the-polls.service    # optional systemd unit for a host binary
│   └── the-polls-backup.*   # systemd timer for nightly backups
├── scripts/backup.sh        # VACUUM INTO backup + S3 upload + retention
└── docs/                    # deployment, operations, launch checklist, security
```

Rules live in [`AGENTS.md`](AGENTS.md). Every crate root declares
`#![forbid(unsafe_code)]`; money is integer kobo; timestamps are Unix seconds
UTC; `polls-core` performs no I/O.

## Configuration

All settings are environment variables documented in
[`.env.example`](.env.example). The admin console has a **Keys** control centre
where the operator can save the Paystack secret/public keys and Google OAuth
client ID/secret plus the admin email allowlist. Console-saved values are
encrypted at rest (ChaCha20-Poly1305, key derived from
`SECRETS_ENCRYPTION_KEY` or `ADMIN_SESSION_HMAC_KEY`), verified where possible
(Paystack keys are checked against the Paystack API before saving), override
the matching environment values immediately, and are never displayed back in
full. HMAC keys, the session key and the bootstrap password hash still live
only in the deployment environment. The console also toggles the 13 documented
switches (`paid_polling_enabled`, `demo_mode`, `open_polls_now`,
`fee_pass_through_confirmed`, and the nine launch sign-offs); overrides are
stored in `admin_settings` and written to the audit trail.

Google sign-in: save the Google OAuth client in the console, register
`<PUBLIC_BASE_URL>/admin/auth/google/callback` as an authorized redirect URI,
and add the allowed admin emails. The login page then shows **Continue with
Google**; the first allowlisted sign-in creates the admin account, and the
email allowlist is enforced on every sign-in.

Roster: the seed contains the presidential race, 28 governorship races, 109
senatorial districts, 350 House of Representatives constituencies and 991 State
House of Assembly constituencies, transcribed from the INEC final-list PDFs.
New races start as `Roster QA pending`; the console's Polls section filters by
race family and has a one-click **Verify all pending rosters** action for each
family (audit-logged). Borno State House of Assembly is absent from the INEC
PDF that was published, so no assembly races are listed for Borno.

## Endpoints worth knowing

| Path | Purpose |
|---|---|
| `GET /` | Home: poll window, federal cards, state finder, live tallies |
| `GET /federal`, `/state`, `/election/{slug}` | Public poll pages and ballot |
| `GET /find`, `/receipt/{id}` | Candidate-blind ballot lookup and receipt |
| `POST /vote` | Ballot form checkout (Pay with Transfer only) |
| `POST /api/vote/init` | JSON checkout initialisation (transfer only; stale `channel` values are ignored) |
| `GET /partials/grid/{scope}`, `/partials/tally/{slug}` | HTML fragments refreshed by `app.js` |
| `GET /api/health` | `degraded` + `reasons` list; `503` only when the DB is down |
| `GET /api/health/ready` | Readiness probe (`503` only when the DB is unreachable) |
| `GET /api/metrics` | Aggregate counters only (no identifiers) |
| `GET /api/elections`, `/api/elections/{slug}`, `/api/tallies` | Public poll and tally JSON |
| `GET /api/receipt/{id}` | Candidate-blind receipt JSON |
| `POST /api/paystack/webhook` | HMAC-SHA512 verified over the raw body |
| `GET /api/paystack/callback` | Browser return; settles via Paystack Verify |
| `GET /admin` | Restricted operations console (session + CSRF) |
| `POST /admin/secrets/paystack`, `/admin/secrets/google` | Save encrypted integration keys (console) |
| `GET /admin/auth/google`, `/admin/auth/google/callback` | Google OAuth admin sign-in |
| `POST /admin/rosters/verify` | Bulk roster sign-off for one race family |
| `GET /assets/app.css`, `/assets/app.js` | Embedded stylesheet and progressive JS |
| `GET /robots.txt`, `/sitemap.xml`, `/favicon.svg`, `/og-image.png` | Metadata |

Security headers (strict CSP without `unsafe-inline`, HSTS, `nosniff`,
`X-Frame-Options: DENY`, Referrer-Policy, COOP/CORP, Permissions-Policy) are
applied to every response, including errors and assets.

## Payment behavior

The product price is **₦100 (10,000 kobo)**. Checkout is **Pay with Transfer
only**: hosted card checkout is retired because it hung on some mobile
browsers. Both `/vote` and `/api/vote/init` force the transfer channel even if
a client posts `channel: "card"`. Pay with Transfer uses a one-time Paystack
charge account with a one-hour expiry; the code computes a conservative
transfer gross-up (₦101.54 at the base price) and shows the exact amount, bank,
account name and account number on the receipt. Do not use Dedicated Virtual
Accounts.

Paystack transaction verification is authoritative. A ballot counts only after
verification of a successful NGN payment for at least the base product amount,
and `paid_at` is checked against the poll cutoff inside the settlement
transaction. Late, duplicate, mismatched or otherwise uncountable successful
transactions are sent for a full refund of the actual paid amount; the UI does
not call the refund complete until Paystack reports it processed. Paystack's
original processing fee is not returned, so maintain a refund reserve.

Settlement takes an exclusive, two-minute claim on a ballot before calling
Paystack Verify, so a webhook, a browser callback and the reconciliation worker
cannot settle the same payment twice. A refund is only requested by the worker
that won the claim.

### Ballot identity

Every ballot has two identifiers:

- A **receipt ID** (`pr_` plus 128 random bits) created at checkout so a
  transfer payer can watch the payment land.
- A **ballot code** (`TP26-XXXXXXXX-XXXXXXXX`) derived with HMAC from the
  verified Paystack transaction id and the election id. It is created only when
  Paystack confirms success. It is one-way, election-scoped, and never reveals
  the candidate or the private payment reference.

`/find` resolves either identifier. Public receipts stay candidate-blind: they
show the poll, the status and the time, never the choice or the payment
reference.

Receipts are candidate-blind. Candidate and location links are detached 60 days
after close. Restricted transaction support references are retained up to one
year, then purged while aggregate results and public receipt status remain.

## CLI

```sh
the-polls                          # serve the site, API, webhook and admin console
the-polls --hash-password          # read a password from stdin, print Argon2 PHC hash
the-polls --backup <dest.sqlite>   # online VACUUM INTO backup + integrity_check
```

`--backup` creates parent directories, refuses to overwrite an existing file,
and prints the destination on success. See
[`scripts/backup.sh`](scripts/backup.sh) for S3 upload and retention.

## Validation

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p polls-web
```

CI runs the same checks on GitHub (`.github/workflows/ci.yml`) and Codeberg
(`.forgejo/workflows/ci.yml`). Tests cover the domain core, SQLite store
(including backup/restore), service layer against a mock Paystack server, web
components, and router-level integration tests for every public route, JSON
API, fragment, asset, webhook/callback and admin console flow.

## Launch gates

Paid polling is intentionally disabled by default. Live checkout requires every
gate below to be true, published non-draft terms, a server secret beginning
`sk_live_`, an HTTPS `PUBLIC_BASE_URL`, `COOKIE_SECURE=true`, and the HMAC /
session secrets configured: terms published, legal review, Paystack live
approval, candidate roster verification, payment/refund rehearsals, permanent
domain, backup and restore verification, refund reserve, and admin controls.
The gate switches are operational attestations, not substitutes for completing
the checklist. If any gate misses the freeze date, move the entire poll window
and publish the new dates before payments begin. Consult
[`docs/LAUNCH-CHECKLIST.md`](docs/LAUNCH-CHECKLIST.md).
