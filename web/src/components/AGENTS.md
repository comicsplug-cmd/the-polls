# Components

Every folder here is one component and owns its own world:

- `<Name>.tsx` — markup and event wiring only.
- `<name>.logic.ts` — pure helpers, constants and state derivation; must be
  testable without React or the DOM.
- `<name>.styles.css` — all CSS for this component; import it from `<Name>.tsx`.
- `<name>.types.ts` — props and shared data shapes.
- `<name>.test.ts` — tests for the logic file (vitest, node environment).
- `index.ts` — the only public entry point. Import via
  `@/components/<name>`, never reach into a sibling's internal files.

When adding a component:
1. Create the folder and the files above.
2. Extract any conditionals or formatting out of JSX into `<name>.logic.ts`.
3. Add tests for the logic.
4. Import styles inside the component file.
5. Export the component and its public types/helpers from `index.ts`.
