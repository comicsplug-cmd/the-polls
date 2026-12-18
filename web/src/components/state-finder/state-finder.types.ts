export type FinderPoll = {
  slug: string;
  title: string;
  region: string;
  is_open: boolean;
  candidates: { party: string }[];
};
