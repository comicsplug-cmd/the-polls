/**
 * Tally ordering, tie detection and share arithmetic.
 *
 * Ordering is descending by count, then alphabetical by party code so that
 * equal counts render in a stable order instead of flickering between polls.
 * A "leader" is only declared when the top count is above zero: a fresh poll
 * with every candidate on 0 has no leader, rather than 18 tied ones.
 */
import type { TallyRow } from "./live-tally.types";

export function sortTally(rows: readonly TallyRow[]): TallyRow[] {
  return [...rows].sort((a, b) => b.total - a.total || a.party.localeCompare(b.party));
}

export function leadersOf(sorted: readonly TallyRow[]): TallyRow[] {
  const topTotal = sorted[0]?.total || 0;
  return topTotal > 0 ? sorted.filter((row) => row.total === topTotal) : [];
}

/** Rounded whole-percent share of the counted total; 0 when nothing is counted. */
export function sharePercent(total: number, counted: number): number {
  return counted ? Math.round((total / counted) * 100) : 0;
}

export function tallyHeading({ isEmpty, compact, previewOnly }: { isEmpty: boolean; compact: boolean; previewOnly: boolean }): string {
  if (isEmpty) return compact ? "Candidate tickets" : "Not counted yet";
  if (previewOnly) return "Preview standings";
  return compact ? "Who's leading?" : "Live standings";
}

export function tallyEyebrow({ isEmpty, compact }: { isEmpty: boolean; compact: boolean }): string {
  if (isEmpty) return "ON THE BALLOT";
  return compact ? "POLL STANDINGS" : "THE COUNT";
}

export function tallyCaption({
  previewOnly,
  updated,
  isEmpty,
  refresh,
}: {
  previewOnly: boolean;
  updated: boolean;
  isEmpty: boolean;
  refresh: boolean;
}): string {
  if (previewOnly) return "Read-only showcase · no payments or live counts";
  if (updated) return "Updated moments ago";
  if (isEmpty) return "Waiting for the first verified ballot.";
  return refresh ? "Server-rendered count · refreshes every 30 seconds" : "Refreshes every 30 seconds";
}
