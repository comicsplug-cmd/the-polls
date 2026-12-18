import type { Tally } from "@/components/live-tally";

export type Poll = {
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
  candidates: { party: string }[];
  is_open: boolean;
};

/** A poll plus its position in the full index, so "POLL / nn" stays stable. */
export type PollRow = { poll: Poll; index: number };

export type PollGridProps = {
  rows: PollRow[];
  initialTallies: Record<string, Tally>;
  featured?: boolean;
  demoMode?: boolean;
};
