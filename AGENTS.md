# The Polls — repository guide

Paid mock-poll app, rewritten as a **single safe Rust binary** on AWS.
`server/` and `web/` are the old TypeScript/Axum implementation and are pending
removal; the new implementation lives in the Cargo workspace below.

## Layout

```
the-polls/
├── AGENTS.md            # this file — repo-wide rules
├── TASK_LIST.md         # rewrite task list and milestone status
├── data/seed/           # election roster seed (embedded by polls-store)
├── crates/
│   ├── polls-core/      # pure domain, config, crypto, money, rate limiter
│   ├── polls-store/     # SQLite schema, migrations, repositories, backup
│   ├── polls-service/   # Paystack, vote, settlement, refunds, workers, admin
│   └── polls-web/       # Axum binary, Maud components, assets, routes
├── deploy/              # legacy deploy files (to be replaced)
└── docs/                # legacy docs (to be replaced)
```

## Rules

- Every crate root declares `#![forbid(unsafe_code)]`; the workspace lints
  forbid unsafe code. No `unsafe` blocks, no raw FFI.
- Money is integer kobo; all persisted timestamps are Unix seconds (i64 UTC).
- `polls-core` performs no I/O. Business rules live in `polls-service`, storage
  in `polls-store`, HTTP/pages in `polls-web`.
- One route file per concern in `crates/polls-web/src/routes/`.
- One component per folder in `crates/polls-web/src/components/`:
  `mod.rs` (Maud view), `logic.rs` (pure helpers + tests), `types.rs`,
  `styles.css`, optional `index.ts`-style entry not applicable in Rust.
- Shared CSS lives in `crates/polls-web/src/shared/styles/` and is concatenated
  with every component `styles.css` by `build.rs` into one embedded stylesheet.
- CSP is strict: no inline scripts or styles. All JS is the embedded
  `assets/app.js`; it is progressive enhancement only.
- Payments are never trusted from the browser callback or webhook body; only
  Paystack Verify is authoritative. Webhook HMAC uses the raw body.

## Validation

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo build -p polls-web
```

Run locally:

```sh
set -a; . .env; set +a
cargo run -p polls-web
```

Generate an admin password hash: `the-polls --hash-password` (stdin).
Back up the database: `the-polls --backup /data/backups/polls-<date>.sqlite`.
