# Shared

Code in this folder is used by **two or more** components or pages. If only one
component uses it, move it into that component folder.

- `api.ts` — server-side API fetchers and `Feed<T>` status handling.
- `preview-data.ts` — bundled fallback used when the API is unreachable.
- `format.ts` — date formatting shared by server and client components.
- `site.ts` — canonical origin and site metadata constants.
- `data/elections.json` — mirror of `data/seed/elections.json` (CI compares them).
- `styles/` — design tokens and primitives loaded once in `app/layout.tsx`:
  - `tokens.css` — `:root` colour/type tokens.
  - `base.css` — reset, shell, typography, buttons, shared form states.
  - `status.css` — status pills, dots, stamps.
  - `poll-section.css` — poll section scaffolding shared by home/federal/state.
  - `election-mast.css` — masthead shared by federal/state/election pages.
  - `document.css` — long-form document pages (method/privacy/terms).
  - `receipt-page.css` — receipt shell shared by find + receipt pages.
