import type { FinderPoll } from "./state-finder.types";

export const MAX_SHOWN = 4;

export function stateName(region: string): string {
  return region.replace(/ State$/, "");
}

export function matchPolls(polls: readonly FinderPoll[], query: string): FinderPoll[] {
  const term = query.trim().toLowerCase();
  if (!term) return polls.filter((poll) => poll.is_open);
  return polls.filter((poll) => `${poll.region} ${poll.title}`.toLowerCase().includes(term));
}

export function buildStatus(query: string, matchCount: number, shownCount: number): string {
  const term = query.trim().toLowerCase();
  const trimmed = query.trim();
  if (!term) {
    return matchCount
      ? `${matchCount} governorship race${matchCount === 1 ? "" : "s"} open now`
      : "No governorship race is open yet — search to preview any ballot";
  }
  if (!matchCount) return `No matches for “${trimmed}”`;
  if (matchCount === 1) return `1 match for “${trimmed}”`;
  return `Showing ${shownCount} of ${matchCount} matches for “${trimmed}” — keep typing to narrow it down`;
}
