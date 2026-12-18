/**
 * Share text for a tally.
 *
 * Kept as a pure function so the wording is testable without a browser. The
 * last line is deliberate: a shared result is the most likely place for these
 * numbers to travel without their context, so the disclaimer travels with them.
 */
import type { ShareInput } from "./share-result.types";

export const SHARE_WATERMARK = "THE POLLS · NOT INEC · A public mock poll";

export function formatShareText({ title, totalCounted, rows, url, limit = 3 }: ShareInput): string {
  const lines: string[] = [`${title} — The Polls`, ""];

  if (totalCounted <= 0) {
    lines.push("No ballots counted yet.");
  } else {
    lines.push(`${totalCounted.toLocaleString("en-NG")} ballot${totalCounted === 1 ? "" : "s"} counted`);
    for (const row of rows.slice(0, limit)) {
      const percent = Math.round((row.total / totalCounted) * 100);
      lines.push(`${row.party} · ${row.name} — ${row.total.toLocaleString("en-NG")} (${percent}%)`);
    }
    if (rows.length > limit) lines.push(`+${rows.length - limit} more on the site`);
  }

  lines.push("");
  if (url) lines.push(url);
  lines.push(SHARE_WATERMARK);
  return lines.join("\n");
}
