/**
 * Date formatting shared by server and client components.
 *
 * Kept out of `api.ts` on purpose: that module owns the server-side fetchers and
 * pulls in the whole offline seed as a fallback. Importing a date helper from it
 * inside a client component would drag the seed JSON into the browser bundle.
 */
export function formatDate(value: string) {
  return new Intl.DateTimeFormat("en-NG", {
    day: "numeric",
    month: "long",
    year: "numeric",
    timeZone: "Africa/Lagos",
  }).format(new Date(value));
}

/** Compact date for the hero window, e.g. "4 Jan". */
export function formatShortDate(value: string) {
  return new Intl.DateTimeFormat("en-NG", {
    day: "numeric",
    month: "short",
    timeZone: "Africa/Lagos",
  }).format(new Date(value));
}
