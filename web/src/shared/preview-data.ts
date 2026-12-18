// Offline fallback used when the API is unreachable.
//
// This is generated, not hand-written: `web/src/shared/data/elections.json` is the same
// file the server seeds from, so the fallback roster can never drift from the
// live one. Regenerate both together rather than editing either by hand.
import seed from "@/shared/data/elections.json";

type SeedCandidate = { party: string; name: string; running_mate: string | null };

type SeedElection = {
  slug: string;
  title: string;
  region: string;
  election_date: string;
  open_at: string;
  close_at: string;
  included: boolean;
  roster_status: string;
  source_url: string;
  source_label: string;
  candidates: SeedCandidate[];
};

const elections = seed.elections as SeedElection[];

/**
 * The fallback is always closed: without the API there is no server clock and
 * no payment verification, so nothing may be voted on or counted.
 */
export const previewElections = elections.map((election) => ({
  ...election,
  is_open: false,
  candidates: election.candidates.map((candidate, index) => ({ id: index + 1, ...candidate })),
}));

export function previewTally(slug: string) {
  const election = previewElections.find((row) => row.slug === slug);
  if (!election) return null;
  return {
    election: election.title,
    total_counted: 0,
    updated_at: new Date().toISOString(),
    preview_only: true,
    results: election.candidates.map((candidate) => ({
      party: candidate.party,
      name: candidate.name,
      running_mate: candidate.running_mate,
      total: 0,
    })),
  };
}
