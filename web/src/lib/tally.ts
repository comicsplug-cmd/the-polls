/**
 * Tally ordering, tie detection and share arithmetic.
 *
 * Ordering is descending by count, then alphabetical by party code so that
 * equal counts render in a stable order instead of flickering between polls.
 * A "leader" is only declared when the top count is above zero: a fresh poll
 * with every candidate on 0 has no leader, rather than 18 tied ones.
 */
export type TallyRow = { party: string; name: string; running_mate?: string | null; total: number };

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
