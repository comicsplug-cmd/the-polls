# The Polls — repository guide

Paid mock-poll app, implemented as a **single safe Rust binary** (Axum + SQLite
+ Maud) deployed on AWS EC2 with Docker Compose and Caddy.

## Layout

```
the-polls/
├── AGENTS.md            # this file — repo-wide rules
├── TASK_LIST.md         # rewrite task list and milestone status
├── Dockerfile           # multi-stage single-binary image
├── docker-compose.yml   # local stack (+ optional Caddy tls profile)
├── docker-compose.prod.yml # EC2 production stack (app + Caddy, /data bind)
├── data/seed/           # election roster seed (embedded by polls-store)
├── crates/
│   ├── polls-core/      # pure domain, config, crypto, money, rate limiter
│   ├── polls-store/     # SQLite schema, migrations, repositories, backup
│   ├── polls-service/   # Paystack, vote, settlement, refunds, workers, admin
│   └── polls-web/       # Axum binary, Maud components, assets, routes
├── deploy/
│   ├── Caddyfile        # HTTPS reverse proxy to app:8080
│   ├── aws/             # CloudFormation (EC2 + EBS + EIP + S3) and notes
│   ├── the-polls.service
│   └── the-polls-backup*.service|timer
├── scripts/backup.sh    # VACUUM INTO backup + optional S3 upload + retention
└── docs/                # AWS deploy, operations, launch checklist, security
```

## Rules

- Every crate root declares `#![forbid(unsafe_code)]`; the workspace lints
  forbid unsafe code. No `unsafe` blocks, no raw FFI.
- Money is integer kobo; all persisted timestamps are Unix seconds (i64 UTC).
- `polls-core` performs no I/O. Business rules live in `polls-service`, storage
  in `polls-store`, HTTP/pages in `polls-web`.
- One route file per concern in `crates/polls-web/src/routes/`.
- One component per folder in `crates/polls-web/src/components/`:
  `mod.rs` (Maud view), `logic.rs` (pure helpers + tests), `types.rs` where
  needed, `styles.css`.
- In Maud templates, non-void elements with no children must use `{}` (for
  example `script src="..." {}` or `span class="dot" {}`), never the `;`
  shorthand: `;` emits an unclosed tag, which breaks scripts, pills and SVG.
- Shared CSS lives in `crates/polls-web/src/shared/styles/` and is concatenated
  with every component `styles.css` by `build.rs` into one embedded stylesheet.
- CSP is strict: no inline scripts or styles. All JS is the embedded
  `assets/app.js`; it is progressive enhancement only. Never add inline event
  handlers, `style="..."` attributes, or `<style>` blocks.
- Payments are never trusted from the browser callback or webhook body; only
  Paystack Verify is authoritative. Webhook HMAC-SHA512 uses the raw body.
- Secrets: HMAC keys, session key and bootstrap hash stay in the deployment
  environment. The admin console may save Paystack keys and the Google OAuth
  client; those are encrypted at rest (`polls_core::crypto::{encrypt_secret,
  decrypt_secret}`), verified before saving where possible, override the env
  values via `App::effective_config`, and must never be rendered back or
  logged. The console also toggles the 13 documented switches.
- Result tallies carry a tiled "NOT INEC" watermark and an Export result image
  button; the exported PNG must keep the NOT INEC disclaimer and watermark.
- The seed covers President, Governorship, Senate, House of Representatives and
  State House of Assembly races; classify slugs with `RaceKind` in
  `polls-web/src/routes/data.rs` rather than assuming everything non-presidential
  is a governorship race.
- The SQLite database is a single file on persistent local storage; run exactly
  one process/container against it. Do not add horizontal scaling.
- Deployment files (CloudFormation, Compose, Caddyfile, systemd) must keep
  Caddy access logging off (Paystack references travel in the callback query).

## Validation

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build --release -p polls-web
```

Run locally:

```sh
set -a; . ./.env; set +a
cargo run -p polls-web
```

Generate an admin password hash: `the-polls --hash-password` (stdin).
Back up the database: `the-polls --backup /data/backups/polls-<date>.sqlite`.
