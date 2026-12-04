/**
 * Receipt status presentation and the state machine's terminal set.
 *
 * The API reports snake_case statuses. Only the four terminal ones stop the
 * receipt page from polling; `payment_pending` and `refund_in_progress` can
 * still change, so the page keeps asking.
 */
export type ReceiptStatusLabel = { title: string; text: string };

export const RECEIPT_STATUS_LABELS: Record<string, ReceiptStatusLabel> = {
  payment_pending: { title: "Payment not confirmed yet", text: "We are waiting for Paystack to confirm your payment. This page updates automatically." },
  counted: { title: "Ballot counted", text: "Your verified ballot is included in the live tally." },
  refund_in_progress: { title: "Refund in progress", text: "This payment could not be counted. A full refund request has been sent to Paystack." },
  refunded: { title: "Refund processed", text: "Paystack has confirmed that the refund was processed." },
  refund_needs_attention: { title: "Refund needs attention", text: "The refund request needs follow-up with Paystack. The support team has been alerted." },
  not_counted: { title: "Ballot not counted", text: "This receipt is not counted. If a payment was completed, a refund request will be tracked here." },
};

/** Statuses that can never change again, so polling stops when one is seen. */
export const TERMINAL_RECEIPT_STATUSES = ["counted", "refunded", "refund_needs_attention", "not_counted"] as const;

export function isTerminalReceiptStatus(status: string): boolean {
  return (TERMINAL_RECEIPT_STATUSES as readonly string[]).includes(status);
}

/** `refund_needs_attention` -> `Refund needs attention`. */
export function humanStatus(value?: string | null): string {
  if (!value) return "Checking";
  const words = value.replaceAll("_", " ");
  return words.charAt(0).toUpperCase() + words.slice(1);
}

/**
 * Pick the copy to show. A receipt with an unrecognised status is treated as
 * not counted — never as counted — so an unknown state cannot overstate a
 * ballot. With no receipt yet, the page shows the pending copy.
 */
export function receiptStatusLabel(status?: string | null): ReceiptStatusLabel {
  if (!status) return RECEIPT_STATUS_LABELS.payment_pending;
  return RECEIPT_STATUS_LABELS[status] || RECEIPT_STATUS_LABELS.not_counted;
}
