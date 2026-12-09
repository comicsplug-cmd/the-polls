# Security review: The Polls

**Scope.** Axum/SQLite API, Next.js web app, admin console, Paystack settlement path, dependency tree, and deployment configuration.

**Method.** Manual review of authentication, authorization, session handling, payment callbacks, webhook verification, input validation, rate limiting, headers, secrets handling, and SQL construction; `cargo audit` against the RustSec advisory database; `npm audit` across production and development dependencies.

**Verdict.** No critical or high-severity vulnerability remains in the production dependency tree or the reviewed request paths. Three Rust advisories and two npm advisories were present at the start and are now resolved. One unmaintained Rust crate remains as a warning with no fixed release.

---

## 1. Fixed during this review

### Rust dependency advisories

`serde_json 1.0.154` carried three advisories:

| Advisory | Issue | Resolution |
|---|---|---|
| RUSTSEC-2026-0649 | `RawValue` map deserialization skipped JSON validation | Upgraded to `1.0.157` |
| RUSTSEC-2026-0650 | Parsing `Value` from untrusted input could overflow the stack | Upgraded to `1.0.157` |
| RUSTSEC-2026-0659 | Boolean map-key deserialization could produce a non-UTF-8 error message | Upgraded to `1.0.157` |

Also updated: `pin-project-lite 0.2.18 → 0.2.19`, `serde/serde_core/serde_derive 1.0.229 → 1.0.230`. The previous versions were yanked.

### npm dependency advisories

| Package | Severity | Issue | Resolution |
|---|---|---|---|
| `cross-spawn` | Critical / high | Command and argument injection on Windows when spawning batch files | Lockfile updated; `npm audit` now reports zero |
| `minimatch` | Low | Shared matcher cache key bypass | Lockfile updated; `npm audit` now reports zero |

Production-only audit (`npm audit --omit=dev`) was already clean; the full development tree is now clean as well.

### Admin data-integrity paths

Four endpoints converted a database fault into a misleading business result:

- `admin_risk_signals` returned an empty signal list.
- `admin_lookup` returned `404 payment not found`.
- `admin_refund_check` returned `404 refund reference not found`.
- `init_vote` returned `400 choose a listed candidate`.

Each now returns `500` with an explicit store-fault message. This matters during an incident: an empty queue or “not found” tells an operator to stop looking when the database is the actual fault.

### Rate-limiter memory bound

The in-process limiter cleaned expired buckets only above 20,000 keys. A caller rotating arbitrary bucket keys could keep the map growing within the active window. It now fails closed for new keys at 50,000 buckets while existing buckets continue to work.

### Early-open settlement consistency

`OPEN_POLLS_NOW` bypasses `open_at` in both the public poll state and settlement. It does **not** bypass `close_at`, `force_closed_at`, roster readiness, or launch gates. A test covers both the early-open case and the close-deadline case.

---

## 2. Controls that held up

- Paystack webhooks verify the raw request body with HMAC-SHA512 and compare in constant time.
- Settlement calls Paystack Verify; the browser callback and webhook body are not trusted as payment proof.
- Candidate choice and location are not sent to Paystack.
- Receipts are candidate-blind and return `no-store`.
- Admin sessions use an HMAC-hashed random token, `HttpOnly`, `SameSite=Strict`, `Path=/api/admin`, and CSRF tokens on state-changing requests.
- Admin sign-in is rate limited per trusted client address; password verification uses Argon2 and runs even when the username is wrong.
- `X-Forwarded-For` is read from the rightmost trusted hop, not the client-controlled leftmost entry.
- SQL uses bound parameters throughout; no dynamic SQL string construction was found.
- The API sets CSP, HSTS, `X-Content-Type-Options`, `X-Frame-Options`, COOP/CORP, Referrer-Policy, and a restrictive Permissions-Policy.
- `/admin` is unlinked, `noindex`, disallowed in `robots.txt`, and protected by server-side session checks.

---

## 3. Residual risks

| Risk | Severity | Assessment |
|---|---|---|
| `chrono 0.4.45` is marked unmaintained | Low | No fixed release; no advisory against current use. Replacing the date library is a larger migration and was not justified for this pass. |
| CSP allows `'unsafe-inline'` for scripts | Medium | Required by the current Next.js inline bootstrap and inline style attributes. A nonce-based CSP would need middleware and a rendering-strategy change; recommend it before handling high-value traffic. |
| Rate limiter is in-process | Medium | Correct for the documented single-instance deployment. A multi-instance deployment needs a shared limiter or sticky routing. |
| Admin console has no second factor | Medium | Strong Argon2 password plus rate limiting only. Add TOTP or WebAuthn before broadening operator access. |
| Public `/api/metrics` exposes aggregate counters | Low | Deliberately unauthenticated for monitoring; contains no payment or personal identifiers. Restrict at the proxy if that changes. |
| SQLite single-writer | Operational | Correct for the current scale; not a confidentiality issue. Keep the database on local persistent storage. |

---

## 4. Verification

```text
cargo audit
  -> 0 vulnerabilities
  -> 1 warning: chrono unmaintained (no fixed upgrade)

npm audit
  -> 0 vulnerabilities (production and development)

cargo test --all-targets
  -> 27 passed

npm test
  -> 52 passed
```

The final API and web builds were also exercised over HTTP: health, config, election pages, sitemap, robots, Open Graph image, admin login, and the authenticated admin overview.
