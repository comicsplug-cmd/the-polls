/**
 * Share text for a tally.
 *
 * Kept as a pure function so the wording is testable without a browser. The
 * last line is deliberate: a shared result is the most likely place for these
 * numbers to travel without their context, so the disclaimer travels with them.
 */
export type ShareRow = { party: string; name: string; total: number };

export const SHARE_WATERMARK = "THE POLLS · NOT INEC · A public mock poll";

export type ShareInput = {
  title: string;
  totalCounted: number;
  rows: readonly ShareRow[];
  url?: string;
  /** How many candidates to list. Defaults to 3. */
  limit?: number;
};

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
