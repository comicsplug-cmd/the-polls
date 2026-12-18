<!-- BEGIN:nextjs-agent-rules -->

## This is NOT the Next.js you know

This version has breaking changes — APIs, conventions, and file structure may all differ from your training data. Read the relevant guide in `node_modules/next/dist/docs/` (resolved from this file's directory; in monorepos the `next` package may not be visible from the repo root) before writing any code. Heed deprecation notices.

This block is written and re-added by `next dev` — verify at `node_modules/next/dist/server/lib/generate-agent-files.js`. Removing it from a diff only re-creates the uncommitted change; committing it with your work keeps the tree clean.

<!-- END:nextjs-agent-rules -->

# Web app structure

```
web/src/
├── app/         # Next.js App Router — thin route files
├── shared/      # only code used by 2+ components/pages (see shared/AGENTS.md)
└── components/  # one folder = one self-contained component (see components/AGENTS.md)
```

Rules:
- One component = one self-contained world: `<Name>.tsx`, `<name>.logic.ts`,
  `<name>.styles.css`, `<name>.types.ts`, `<name>.test.ts`, `index.ts`.
- Import components through `@/components/<name>` (the `index.ts`), never a
  sibling's internal file.
- Put code in `shared/` only when two or more components/pages use it.
- Route files in `app/` stay thin; page-only CSS sits beside the route as
  `page.styles.css`. Shared CSS is imported once in `app/layout.tsx`.
- Keep class names stable when moving CSS between files.
- Validate with `npm test && npm run lint && npm run build`.
