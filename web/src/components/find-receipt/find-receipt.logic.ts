/**
 * Receipt identifier normalisation.
 *
 * Two identifiers reach this code, and both are candidate-blind:
 *  - a receipt ID, created at checkout: `pr_` + 32 hex characters
 *  - a ballot code, created once Paystack confirms payment: `TP<YY>-XXXXXXXX-XXXXXXXX`
 *
 * Receipt IDs are case-insensitive hex, so they are folded to lower case.
 * Ballot codes are upper case by construction, so they are folded up.
 * Anything else returns null and is never sent to the API.
 */
export function normaliseReceiptId(input: string): string | null {
  const trimmed = input.trim();
  if (/^pr_[0-9a-f]{32}$/i.test(trimmed)) return trimmed.toLowerCase();
  const upper = trimmed.toUpperCase();
  // The year prefix is accepted for any two digits so a code minted in the next
  // cycle (TP27-…) still resolves. Hardcoding 26 made every 2027 ballot code
  // unlookupable.
  if (/^TP\d{2}-[0-9A-F]{8}-[0-9A-F]{8}$/.test(upper)) return upper;
  return null;
}
