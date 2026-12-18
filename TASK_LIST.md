# The Polls — Rust rewrite task list

Status as of 18 December 2026, 21:25 CET. All six tasks are complete.

| # | Task | Status | Active form |
|---|------|--------|-------------|
| 1 | Scaffold Rust workspace and polls-core | ✅ completed | Scaffolding Rust workspace and polls-core |
| 2 | Build polls-store SQLite layer | ✅ completed | Building polls-store SQLite layer |
| 3 | Implement polls-service use cases | ✅ completed | Implementing polls-service use cases |
| 4 | Build Rust web frontend public pages | ✅ completed | Building Rust web frontend public pages |
| 5 | Build Rust admin console | ✅ completed | Building Rust admin console |
| 6 | Replace deploy, CI, docs for single Rust binary on AWS | ✅ completed | Replacing deploy, CI, docs for single Rust binary on AWS |

## 1. Scaffold Rust workspace and polls-core — completed

Create Cargo workspace (`polls-core`, `polls-store`, `polls-service`, `polls-web`),
forbid unsafe code, implement domain types, config, crypto, validation, rate
limiter, poll state/tally logic with unit tests. Push milestone 1 to Codeberg.

**Delivered:** workspace + `#![forbid(unsafe_code)]`; 32 core tests; config with
launch gates, test-key-only demo mode, strict rate-limit namespaces, integer
kobo money, Unix-second timestamps, ballot-code HMAC, receipt normalisation.

## 2. Build polls-store SQLite layer — completed

SQLite schema/migrations with epoch timestamps and indexes, seed (no roster
overwrite), repositories for elections/candidates/ballots/payments/refunds/admin/
audit/archive; integration tests including archive idempotency and refund claims.

**Delivered:** 13 store tests covering seed preservation, checkout/receipt,
claim-once settlement, card-lock duplicate, atomic refund claim/retry, surplus
refund, archive written exactly once, 365-day purge, admin audit/session rules,
and a consistent backup/restore that refuses to overwrite.

## 3. Implement polls-service use cases — completed

Paystack HTTP client, vote init, settlement with claim token + claim release,
refunds with atomic claim and surplus, reconciliation/retention/archive workers,
admin auth/session/settings/accounts/audit with mock-server tests.

**Delivered:** 8 service integration tests against a local mock Paystack server:
card/transfer checkout, webhook settlement once, late payment refunded once,
concurrent refund retry sends one request, admin login/session/CSRF/disable,
worker cycle expiry + reconciliation.

## 4. Build Rust web frontend public pages — completed

Axum app, Maud components per folder with CSS, shared design tokens (contrast
fixed), layout, home/federal/state/election/find/receipt/method/privacy/terms/
archive pages, assets, security headers/CSP without unsafe-inline, JSON API.

**Delivered:** 13 component folders, embedded CSS bundle + vanilla JS
progressive enhancement, strict CSP, all public routes, HTML fragments for
tally/grid/receipt refresh, JSON API endpoints, Paystack webhook/callback,
24 web unit tests + 24 router-level integration tests covering every page,
error page, fragment, asset, API contract, vote form/API, receipt privacy,
webhook HMAC, callback redirects, rate limits and store-fault pages.

**Verification & fixes:** fixed unclosed Maud empty elements (`script`,
`status-dot`, hero rule, SVG shapes) that broke script loading and status pills;
Playwright + axe-core audits on desktop (1440×1000) and mobile (390×844)
report zero violations, zero console errors and no horizontal overflow; fixed
brand accessible name, unique tally region labels, keyboard-focusable tables,
and darkened `--gold` to reach 5.3:1 on the wall background.

## 5. Build Rust admin console — completed

Server-rendered admin console: login/logout with rate limiting and constant-time
hashing, stable CSRF, dashboard, settings toggles, elections roster/force-close/
reopen, refunds retry/check/surplus, payment lookup, accounts, audit log,
confirmations and busy states, store-fault handling.

**Delivered:** admin component + routes implemented end to end; 24 router
integration tests (shared with the web suite) cover login/logout, cookie flags,
CSRF rejection, settings toggle + audit, roster/close/reopen, account creation,
disabling an admin ends their session, self/last-admin protection, payment
lookup + audit, refund error paths, own-password change (signs out other
sessions) and a clear 500 page on store fault. Fixed the double-mapped notice
bug so success notices render after redirects.

## 6. Replace deploy, CI, docs for single Rust binary on AWS — completed

Dockerfile multi-stage, compose + Caddy, AWS CloudFormation for EC2+EBS+EIP+S3
backups, backup subcommand/script, CI workflows on Codeberg/GitHub, README/docs/
AGENTS updated; removed old `web/` and `server/` trees; final tests and pushes.

**Delivered:**
- Root `Dockerfile`: `rust:1.94-bookworm` build → `debian:bookworm-slim`
  runtime, non-root uid 10001, `/data` volume, healthcheck, binary size guard.
- `docker-compose.yml` (local, optional Caddy `tls` profile) and
  `docker-compose.prod.yml` (app + Caddy, EBS bind mount `/data:/data`).
- `deploy/Caddyfile`: single upstream `app:8080`, no access log.
- `deploy/aws/cloudformation.yml`: VPC/subnet/IGW, EC2 (AL2023 + Docker +
  compose plugin + swap), encrypted gp3 EBS mounted at `/data`, Elastic IP,
  SSM-only access, IAM role + private versioned encrypted S3 backup bucket.
- `scripts/backup.sh`: `the-polls --backup` + optional S3 upload + local
  retention; works with host binary or Compose container. `--backup` now creates
  parent directories. systemd units for host binary, Compose host and timer.
- CI: `.github/workflows/ci.yml` (fmt, clippy, test, release build, cargo audit,
  Docker build) and `.forgejo/workflows/ci.yml` for Codeberg; dependabot
  updated for the single workspace/image.
- `.env.example`, `.gitignore`, `.dockerignore`, `AGENTS.md`, `README.md`,
  `docs/AWS-DEPLOY.md`, `docs/OPERATIONS.md`, `docs/LAUNCH-CHECKLIST.md`,
  `docs/SECURITY-REVIEW.md` rewritten for the single binary.
- Removed legacy `web/`, `server/`, old deploy units/scripts, Python scripts,
  and obsolete GitHub workflows.
- Final validation: `cargo fmt --all --check`, `cargo clippy --workspace
  --all-targets -- -D warnings`, `cargo test --workspace` (102 tests pass),
  `cargo build --release --locked -p polls-web` (8.9 MB binary).

## Milestone pushes to Codeberg

- `Milestone 1: safe Rust workspace, domain core and SQLite store`
- `Milestone 2: service layer — vote, settlement, refunds, workers, admin auth`
- `Milestone 3: Rust web app, admin console and task list`
- Current commit: web/admin integration tests, accessibility fixes, and
  single-binary deploy/CI/docs on AWS (this push)
