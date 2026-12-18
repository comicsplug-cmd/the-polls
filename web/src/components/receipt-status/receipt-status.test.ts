import { describe, expect, it } from "vitest";
import {
  RECEIPT_STATUS_LABELS,
  TERMINAL_RECEIPT_STATUSES,
  humanStatus,
  isTerminalReceiptStatus,
  receiptStatusLabel,
} from "./receipt-status.logic";

describe("humanStatus", () => {
  it("turns snake_case into a sentence", () => {
    expect(humanStatus("refund_needs_attention")).toBe("Refund needs attention");
  });

  it("capitalises a single word", () => {
    expect(humanStatus("counted")).toBe("Counted");
  });

  it("falls back to Checking for a missing value", () => {
    expect(humanStatus(undefined)).toBe("Checking");
    expect(humanStatus(null)).toBe("Checking");
    expect(humanStatus("")).toBe("Checking");
  });
});

describe("isTerminalReceiptStatus", () => {
  it("treats the four final states as terminal", () => {
    for (const status of TERMINAL_RECEIPT_STATUSES) {
      expect(isTerminalReceiptStatus(status)).toBe(true);
    }
  });

  it("keeps polling while payment is pending", () => {
    expect(isTerminalReceiptStatus("payment_pending")).toBe(false);
  });

  it("keeps polling while a refund is in progress", () => {
    expect(isTerminalReceiptStatus("refund_in_progress")).toBe(false);
  });

  it("treats an unknown status as non-terminal, so the page re-checks", () => {
    expect(isTerminalReceiptStatus("something_new")).toBe(false);
  });
});

describe("receiptStatusLabel", () => {
  it("returns the copy for a known status", () => {
    expect(receiptStatusLabel("counted")).toEqual(RECEIPT_STATUS_LABELS.counted);
  });

  it("shows the pending copy before any receipt has loaded", () => {
    expect(receiptStatusLabel(undefined)).toEqual(RECEIPT_STATUS_LABELS.payment_pending);
    expect(receiptStatusLabel(null)).toEqual(RECEIPT_STATUS_LABELS.payment_pending);
  });

  it("never overstates an unknown status: it degrades to not counted", () => {
    expect(receiptStatusLabel("totally_unknown")).toEqual(RECEIPT_STATUS_LABELS.not_counted);
    expect(receiptStatusLabel("totally_unknown").title).not.toBe(RECEIPT_STATUS_LABELS.counted.title);
  });

  it("has copy for every status the API can send", () => {
    for (const status of ["payment_pending", "counted", "refund_in_progress", "refunded", "refund_needs_attention", "not_counted"]) {
      expect(RECEIPT_STATUS_LABELS[status]).toBeDefined();
    }
  });
});
