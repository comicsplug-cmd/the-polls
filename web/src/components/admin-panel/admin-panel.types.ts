export type Refund = {
  receipt_id: string;
  election: string;
  status: string;
  actual_amount_kobo?: number | null;
  refund_status?: string | null;
  refund_reference?: string | null;
};

export type Lookup = {
  receipt_id: string;
  poll: string;
  status: string;
  base_amount_kobo?: number;
  actual_amount_kobo?: number | null;
  surplus_kobo?: number | null;
  refund_status?: string | null;
};

export type RiskSignal = { poll: string; repeated_device_groups: number; ballots_with_repeats: number };

export type OverviewElection = {
  slug: string;
  title: string;
  open_at: string;
  close_at: string;
  included: number;
  roster_status: string;
  force_closed_at?: string | null;
  counted: number;
  awaiting_payment: number;
  refunds: number;
};

export type Overview = {
  mode: string;
  demo_mode: boolean;
  open_polls_now: boolean;
  paystack_key_mode: "test" | "live" | "unknown" | "missing";
  payments_ready: boolean;
  launch_gates_complete: boolean;
  terms_version: string;
  elections: OverviewElection[];
};

export type SettingItem = { key: string; enabled: boolean; source: string };

export type AdminAccount = {
  id: number;
  username: string;
  active: number;
  created_at?: string | null;
  last_login_at?: string | null;
};

export type SettingGroupItem = { key: string; label: string; help: string };

export type SettingGroup = { title: string; blurb: string; items: SettingGroupItem[] };
