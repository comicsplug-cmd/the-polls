export type ReceiptStatusLabel = { title: string; text: string };

export type Receipt = {
  receipt_id: string;
  ballot_code?: string | null;
  poll: string;
  status: string;
  created_at: string;
  counted_at?: string | null;
};

export type Problem = "missing" | "invalid" | "unavailable";
