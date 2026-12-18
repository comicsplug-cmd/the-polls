# The Polls — Rust rewrite task list

Tracked in the WorkBuddy task list. Status as of 18 December 2026, 20:24 CET.

| # | Task | Status | Active form |
|---|------|--------|-------------|
| 1 | Scaffold Rust workspace and polls-core | ✅ completed | Scaffolding Rust workspace and polls-core |
| 2 | Build polls-store SQLite layer | ✅ completed | Building polls-store SQLite layer |
| 3 | Implement polls-service use cases | ✅ completed | Implementing polls-service use cases |
| 4 | Build Rust web frontend public pages | 🔄 in progress | Building Rust web frontend public pages |
| 5 | Build Rust admin console | ⏳ pending | Building Rust admin console |
| 6 | Replace deploy, CI, docs for single Rust binary on AWS | ⏳ pending | Replacing deploy, CI, docs for single Rust binary on AWS |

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

**Delivered:** 12 store tests covering seed preservation, checkout/receipt,
claim-once settlement, card-lock duplicate, atomic refund claim/retry, surplus
refund, archive written exactly once, 365-day purge, admin audit/session rules.

## 3. Implement polls-service use cases — completed

Paystack HTTP client, vote init, settlement with claim token + claim release,
refunds with atomic claim and surplus, reconciliation/retention/archive workers,
admin auth/session/settings/accounts/audit with mock-server tests.

**Delivered:** 8 service integration tests against a local mock Paystack server:
card/transfer checkout, webhook settlement once, late payment refunded once,
concurrent refund retry sends one request, admin login/session/CSRF/disable,
worker cycle expiry + reconciliation.

## 4. Build Rust web frontend public pages — in progress

Axum app, Maud components per folder with CSS, shared design tokens (contrast
fixed), layout, home/federal/state/election/find/receipt/method/privacy/terms/
archive pages, assets, security headers/CSP without unsafe-inline, JSON API.

**Delivered so far:** 13 component folders (`site_header`, `site_footer`, `hero`,
`poll_card`, `tally`, `vote_panel`, `state_finder`, `receipt_view`,
`candidate_table`, `admin_console`, ...), embedded CSS bundle + vanilla JS
progressive enhancement, strict CSP, all public routes, HTML fragments for
tally/grid/receipt refresh, JSON API endpoints, Paystack webhook/callback,
24 web unit tests, end-to-end smoke test of every route on a local server.

**Remaining:** web integration tests (router oneshot), visual/a11y verification,
final copy and design polish.

## 5. Build Rust admin console — pending

Server-rendered admin console: login/logout with rate limiting and constant-time
hashing, stable CSRF, dashboard, settings toggles, elections roster/force-close/
reopen, refunds retry/check/surplus, payment lookup, accounts, audit log,
confirmations and busy states, store-fault handling.

**Delivered so far:** admin component + routes implemented end to end (login,
logout, CSRF, settings, roster, close/reopen, refunds, lookup, accounts, audit
pagination, audit trail, risk signals). Smoke-tested 303 redirects, 403 on bad
CSRF, audit entries. Marked pending until integration tests and final review.

## 6. Replace deploy, CI, docs for single Rust binary on AWS — pending

Dockerfile multi-stage, compose + Caddy, AWS CloudFormation for EC2+EBS+EIP+S3
backups, backup subcommand/script, CI workflows on Codeberg/GitHub, README/docs/
AGENTS updated; remove old `web/` and `server/` trees; final tests and pushes.

**Delivered so far:** `--hash-password` and `--backup` (VACUUM INTO + integrity
check) subcommands. No deploy files updated yet.

## Milestone pushes to Codeberg

- `Milestone 1: safe Rust workspace, domain core and SQLite store`
- `Milestone 2: service layer — vote, settlement, refunds, workers, admin auth`
- Current commit: Rust web frontend + admin console (this push)
