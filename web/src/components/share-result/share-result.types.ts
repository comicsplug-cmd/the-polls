export type ShareRow = { party: string; name: string; total: number };

export type ShareInput = {
  title: string;
  totalCounted: number;
  rows: readonly ShareRow[];
  url?: string;
  /** How many candidates to list. Defaults to 3. */
  limit?: number;
};
