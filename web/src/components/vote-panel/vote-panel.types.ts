export type Candidate = { id: number; party: string; name: string; running_mate?: string | null };

export type Transfer = {
  bank?: string | null;
  account_name?: string | null;
  account_number?: string | null;
  expires_at?: string | null;
  message: string;
};

export type Checkout = {
  receipt_id: string;
  channel: string;
  base_amount_kobo: number;
  requested_amount_kobo: number;
  estimated_fee_kobo: number;
  checkout_url?: string | null;
  transfer?: Transfer | null;
};

export type VoteChannel = "card" | "transfer";

export type VotePanelProps = {
  slug: string;
  candidates: Candidate[];
  isOpen: boolean;
  closed: boolean;
  openAt: string;
  included: boolean;
  termsVersion: string;
  demoMode: boolean;
};
