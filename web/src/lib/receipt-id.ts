/**
 * Receipt identifier normalisation.
 *
 * Two identifiers reach this code, and both are candidate-blind:
 *  - a receipt ID, created at checkout: `pr_` + 32 hex characters
 *  - a ballot code, created once Paystack confirms payment: `TP26-XXXXXXXX-XXXXXXXX`
 *
 * Receipt IDs are case-insensitive hex, so they are folded to lower case.
 * Ballot codes are upper case by construction, so they are folded up.
 * Anything else returns null and is never sent to the API.
 */
export function normaliseReceiptId(input: string): string | null {
  const trimmed = input.trim();
  if (/^pr_[0-9a-f]{32}$/i.test(trimmed)) return trimmed.toLowerCase();
  const upper = trimmed.toUpperCase();
  if (/^TP26-[0-9A-F]{8}-[0-9A-F]{8}$/.test(upper)) return upper;
  return null;
}
