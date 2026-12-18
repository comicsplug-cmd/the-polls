# Security review: The Polls

**Scope.** The single safe-Rust binary: `polls-core` (domain, config, crypto,
money, rate limiter), `polls-store` (SQLite schema, repositories, backup),
`polls-service` (Paystack, settlement, refunds, workers, admin), `polls-web`
(Axum router, Maud views, embedded assets), and the deployment configuration
(Dockerfile, Compose, CloudFormation, Caddyfile, systemd units).

**Method.** Manual review of authentication, authorization, session handling,
payment callbacks, webhook verification, input validation, rate limiting,
security headers, secrets handling, SQL construction and backup/restore; the
router-level integration suite exercises headers, cookies, CSRF, rate limits
and error contracts over real HTTP requests; Playwright + axe-core audits run
against desktop and mobile pages and the authenticated admin console.

**Verdict.** No critical or high-severity vulnerability remains in the reviewed
request paths or deployment configuration. The rewrite removed the previous
Node.js runtime, the two-service split, and the `'unsafe-inline'` CSP exception.

---

## 1. Controls in place

- **No `unsafe`:** every crate root declares `#![forbid(unsafe_code)]` and the
  workspace lints forbid unsafe code.
- **Payment proof:** Paystack webhooks verify the raw request body with
  HMAC-SHA512 in constant time. Settlement calls Paystack Verify; the browser
  callback and webhook body are not trusted as payment proof. Candidate choice
  and location are not sent to Paystack.
- **Settlement races:** settlement takes an exclusive two-minute claim before
  calling Paystack Verify; a webhook, callback and reconciliation worker cannot
  settle the same payment twice. Refunds use an atomic claim, so concurrent
  retries send one provider request.
- **Receipts:** candidate-blind, `no-store`, and never contain the payment
  reference. `/find` accepts only a `pr_` receipt ID or `TPyy-XXXXXXXX-XXXXXXXX`
  ballot code.
- **Admin sessions:** random token hashed with HMAC-SHA256, cookie scoped to
  `Path=/admin`, `HttpOnly`, `SameSite=Strict`, `Secure` when configured;
  CSRF token derived from the session and required on every mutating route.
  Password verification uses Argon2 and runs even for unknown usernames so
  timing does not reveal account existence. Disabling an account ends live
  sessions immediately; the last active admin cannot be disabled.
- **Rate limiting:** in-process sliding windows per namespace (`vote_init`,
  `admin_login`, `callback_ip`, `callback_ref`, `receipt_lookup`) with separate
  key tables so attacker-controlled keys cannot exhaust admin-login capacity.
  `X-Forwarded-For` is read from the rightmost trusted hop, not the
  client-controlled leftmost entry. `TRUSTED_PROXY_HOPS` must match the
  deployment.
- **CSP and headers:** strict CSP without `unsafe-inline` (`script-src 'self'`;
  `style-src 'self'`), HSTS, `X-Content-Type-Options: nosniff`,
  `X-Frame-Options: DENY`, `Referrer-Policy: no-referrer`, COOP/CORP and a
  restrictive Permissions-Policy on every response, including errors and
  assets. All JS is the embedded `assets/app.js`; no inline event handlers or
  style attributes are rendered.
- **Input handling:** SQL uses bound parameters throughout; the only dynamic
  SQL is the `VACUUM INTO` backup path, which escapes single quotes and is
  operator-supplied. Request bodies are capped at 64 KiB. Forms are parsed with
  typed Axum extractors.
- **Store faults:** database failures render a clear `500` page/JSON error
  instead of an empty queue or a misleading "not found".
- **Admin surface:** `/admin` is unlinked, `noindex` (meta tag and
  `X-Robots-Tag`), disallowed in `robots.txt`, and protected by server-side
  session checks. Secrets are never entered or displayed in the console.
- **Deployment:** container runs as non-root uid 10001; runtime image contains
  only CA certificates, curl and the binary. The EC2 template opens only 80/443
  (administration through SSM Session Manager), encrypts EBS and S3, blocks
  public S3 access, requires TLS for the bucket, and keeps the backup bucket
  private with versioning and lifecycle expiry. Caddy access logging stays off
  because callback references travel in the query string.

## 2. Fixed during this pass

- **Unclosed HTML elements:** Maud's empty-element shorthand (`;`) emitted
  `<script src="/assets/app.js" defer>` without `</script>` and left
  `status-dot` spans, the hero rule and SVG shapes unclosed, which broke script
  loading and status pills. All non-void elements now use explicit empty blocks
  (`{}`), and the integration suite asserts exactly one external script tag and
  no inline styles.
- **Dashboard notices:** the console mapped notice codes to text twice, so
  success notices never appeared after redirects. The raw code is now passed to
  the view and rendered once.
- **Accessibility:** the brand link's `aria-label` no longer overrides its
  visible text; tally regions have unique accessible names; scrollable tables
  are keyboard-focusable; `--gold` was darkened (`#8a5a12` → `#7a4e0d`) so
  gold-on-wall text reaches 5.3:1 (was 4.3:1). Playwright + axe-core reports
  zero violations across all public pages, the admin console, and mobile
  viewports.
- **Clippy/fmt drift:** `is_multiple_of`, `items_after_test_module`,
  `type_complexity` and `too_many_arguments` cleanups; formatting is enforced
  in CI.
- **Backup ergonomics:** `--backup` now creates parent directories and the
  backup path has a store test covering a consistent restore and refusal to
  overwrite an existing file.

## 3. Residual risks

| Risk | Severity | Assessment |
|---|---|---|
| Rate limiter is in-process | Medium | Correct for the documented single-instance deployment. A multi-instance deployment would need a shared limiter; do not run more than one writer against SQLite. |
| Admin console has no second factor | Medium | Strong Argon2 password plus rate limiting only. Add TOTP or WebAuthn before broadening operator access. |
| Public `/api/metrics` exposes aggregate counters | Low | Deliberately unauthenticated for monitoring; contains no payment or personal identifiers. Restrict at the proxy if that changes. |
| SQLite single-writer | Operational | Correct for the current scale; not a confidentiality issue. Keep the database on the persistent EBS volume and run one container. |
| Backups are encrypted at rest but not client-side | Low | S3 SSE-S3 + TLS + private bucket + IAM scoping. Add a separate KMS key or client-side encryption if the threat model includes the AWS account itself. |
| `chrono` maintenance status | Low | No advisory against current use; revisit if a fixed replacement is needed. |
| Dependency advisories | Low | `cargo audit` runs in CI; review and upgrade promptly. |

## 4. Verification

```text
cargo fmt --all --check                  -> clean
cargo clippy --workspace --all-targets -- -D warnings -> clean
cargo test --workspace                   -> all tests pass
  polls-core unit tests                  -> 32
  polls-store integration tests          -> 13
  polls-service mock-Paystack tests      -> 8
  polls-web unit tests                   -> 24
  polls-web router integration tests     -> 24
cargo build --release -p polls-web       -> single binary
```

The web integration suite covers every public page, error page, fragment,
asset, metadata endpoint, JSON API contract, vote form/API checkout, receipt
privacy, webhook signature verification, callback redirects, rate limits, admin
login/logout, CSRF rejection, settings/roster/close/reopen, account creation
and disabling, payment lookup, refund error paths, and store-fault rendering.
Playwright + axe-core audits were run against the local server for all public
pages at 1440×1000 and key pages at 390×844 plus the authenticated admin
console; no horizontal overflow, console errors, or axe violations remained.
