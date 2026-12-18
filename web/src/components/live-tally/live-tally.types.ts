export type TallyRow = { party: string; name: string; running_mate?: string | null; total: number };

export type Tally = {
  election: string;
  total_counted: number;
  /** When the tally data last changed; null when nothing has been counted. */
  updated_at: string | null;
  preview_only?: boolean;
  results: TallyRow[];
};
