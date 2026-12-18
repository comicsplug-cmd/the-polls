# The Polls — repository guide

Paid mock-poll app: Next.js web app (`web/`) + Axum/SQLite API (`server/`).

## Layout

```
the-polls/
├── AGENTS.md                 # this file — repo-wide rules
├── data/seed/                # election roster seed (embedded by the API)
├── deploy/                   # Caddy, systemd, AWS CloudFormation, backup
├── docs/                     # operations, launch checklist, security review
├── scripts/                  # operator helpers
├── server/                   # Rust API — one module per concern
└── web/                      # Next.js app
    ├── AGENTS.md             # web-specific rules + Next.js version notes
    └── src/
        ├── app/              # thin route files only (App Router)
        ├── shared/           # code used by 2+ components/pages
        │   ├── api.ts        # server-side API fetchers + fallback
        │   ├── preview-data.ts
        │   ├── format.ts
        │   ├── site.ts
        │   ├── data/         # bundled seed mirror (CI checks parity)
        │   └── styles/       # tokens + shared primitives
        └── components/       # one folder = one self-contained component
```

## Component rule

**One component = one self-contained world.** A component folder owns its markup,
logic, styles, types, tests and public entry point:

```
web/src/components/<name>/
├── <Name>.tsx              # rendering only; no business rules inline
├── <name>.logic.ts         # pure functions, constants, state helpers
├── <name>.styles.css       # every CSS rule this component needs
├── <name>.types.ts         # props and data shapes
├── <name>.test.ts          # tests for <name>.logic.ts
├── index.ts                # public entry point — the only import path
└── AGENTS.md               # optional folder-specific rules
```

Rules:
- Import another component only through its `index.ts` (`@/components/<name>`).
- Put code in `shared/` only when two or more components/pages use it. If only
  one component uses it, it belongs in that component's `.logic.ts`.
- Components import their own `*.styles.css`; shared primitives live in
  `shared/styles/` and are loaded once in `app/layout.tsx`.
- Route files in `app/` stay thin: fetch data, choose a component, render.
  Page-only styles live next to the route as `page.styles.css`.
- Keep the existing class names in CSS — the split moved rules, not names.

## Validation

```sh
cd web && npm test && npm run lint && npm run build
cd server && cargo fmt --all --check && cargo clippy --all-targets -- -D warnings && cargo test --all-targets
```

CI also checks that `data/seed/elections.json` equals
`web/src/shared/data/elections.json` and that `TERMS_VERSION` in
`server/src/models.rs` equals `PREVIEW_TERMS_VERSION` in `web/src/shared/api.ts`.
