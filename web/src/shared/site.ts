/**
 * One canonical origin for metadata, sitemap, robots, and structured data.
 *
 * Production must set NEXT_PUBLIC_SITE_URL to the public HTTPS origin. The
 * localhost fallback keeps development previews valid without leaking a
 * production hostname into the repository.
 */
export const SITE_URL = (process.env.NEXT_PUBLIC_SITE_URL || "http://127.0.0.1:3000").replace(/\/+$/, "");

export const SITE_NAME = "The Polls";
export const SITE_TAGLINE = "Independent Nigerian mock polls and public results";
export const SITE_DESCRIPTION =
  "A public record of Nigerian mock polls. Independent, candidate records sourced from INEC, and transparent about the method.";

export function absoluteUrl(path = "/") {
  return new URL(path, `${SITE_URL}/`).toString();
}
