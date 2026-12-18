import { describe, expect, it } from "vitest";
import { recordNumber, statusLabel } from "./poll-grid.logic";
import type { Poll } from "./poll-grid.types";

const poll = (overrides: Partial<Poll> = {}): Poll => ({
  slug: "president-2027",
  title: "President of Nigeria",
  region: "Nigeria",
  election_date: "2027-01-16",
  open_at: "2026-12-26T00:00:00+01:00",
  close_at: "2027-01-04T23:59:59+01:00",
  included: true,
  roster_status: "ready",
  source_url: "https://example.test/source.pdf",
  source_label: "Source",
  candidates: [],
  is_open: false,
  ...overrides,
});

describe("statusLabel", () => {
  it("marks an excluded or unverified roster as in progress in live mode", () => {
    expect(statusLabel(poll({ included: false }), false)).toBe("ROSTER CHECK IN PROGRESS");
    expect(statusLabel(poll({ roster_status: "pending_final_legal_and_qa" }), false)).toBe("ROSTER CHECK IN PROGRESS");
  });

  it("lets demo mode bypass the roster gate", () => {
    expect(statusLabel(poll({ roster_status: "pending_final_legal_and_qa" }), true)).toBe("SCHEDULED POLL");
  });

  it("shows the open label when the poll is open", () => {
    expect(statusLabel(poll({ is_open: true }), false)).toBe("OPEN · VOTE NOW");
    expect(statusLabel(poll({ is_open: true }), true)).toBe("OPEN · TEST BALLOT");
  });

  it("shows the scheduled label when the poll is not open", () => {
    expect(statusLabel(poll(), false)).toBe("SCHEDULED POLL");
  });
});

describe("recordNumber", () => {
  it("pads the zero-based index to two digits", () => {
    expect(recordNumber(0)).toBe("01");
    expect(recordNumber(28)).toBe("29");
  });
});
