import type { Poll } from "./poll-grid.types";

// Demo mode bypasses the roster gate on the server, so the pill has to bypass it
// too. It did not, and the presidential card read "ROSTER CHECK IN PROGRESS"
// directly beside a "Vote now" button.
export function statusLabel(election: Poll, demoMode: boolean): string {
  if (!demoMode && (!election.included || election.roster_status !== "ready")) return "ROSTER CHECK IN PROGRESS";
  return election.is_open ? (demoMode ? "OPEN · TEST BALLOT" : "OPEN · VOTE NOW") : "SCHEDULED POLL";
}

export function recordNumber(index: number): string {
  return String(index + 1).padStart(2, "0");
}
