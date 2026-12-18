import { describe, expect, it } from "vitest";
import {
  NIGERIAN_STATES,
  buildVoteInitPayload,
  filterCandidates,
  naira,
  submitLabel,
  voteButtonHint,
} from "./vote-panel.logic";
import type { Candidate } from "./vote-panel.types";

const CANDIDATES: Candidate[] = [
  { id: 1, party: "APC", name: "Tinubu Bola Ahmed", running_mate: "Shettima Kashim" },
  { id: 2, party: "PDP", name: "Onor Sandy Ojang", running_mate: "Okowa Ifeanyi" },
  { id: 3, party: "LP", name: "Okereke Sunday Chibuzo", running_mate: null },
];

describe("NIGERIAN_STATES", () => {
  it("lists 36 states plus the FCT", () => {
    expect(NIGERIAN_STATES).toHaveLength(37);
    expect(NIGERIAN_STATES.map(([code]) => code)).toContain("FC");
  });
});

describe("naira", () => {
  it("formats kobo as naira with two decimals", () => {
    expect(naira(10_000)).toContain("100.00");
    expect(naira(10_153)).toContain("101.53");
  });
});

describe("filterCandidates", () => {
  it("returns every candidate when the search is empty", () => {
    expect(filterCandidates(CANDIDATES, "  ")).toHaveLength(3);
  });

  it("matches by name, party or running mate, case-insensitively", () => {
    expect(filterCandidates(CANDIDATES, "tinubu").map((c) => c.party)).toEqual(["APC"]);
    expect(filterCandidates(CANDIDATES, "lp").map((c) => c.party)).toEqual(["LP"]);
    expect(filterCandidates(CANDIDATES, "okowa").map((c) => c.party)).toEqual(["PDP"]);
  });

  it("returns nothing when no candidate matches", () => {
    expect(filterCandidates(CANDIDATES, "zzz")).toEqual([]);
  });
});

describe("voteButtonHint", () => {
  it("is null when the form is ready", () => {
    expect(voteButtonHint({ busy: false, isOpen: true, closed: false, party: "APC", accepted: true, candidateCount: 3 })).toBeNull();
  });

  it("is null while busy", () => {
    expect(voteButtonHint({ busy: true, isOpen: true, closed: false, party: "", accepted: false, candidateCount: 3 })).toBeNull();
  });

  it("explains closed and not-yet-open polls", () => {
    expect(voteButtonHint({ busy: false, isOpen: false, closed: true, party: "APC", accepted: true, candidateCount: 3 })).toBe("This poll has closed.");
    expect(voteButtonHint({ busy: false, isOpen: false, closed: false, party: "APC", accepted: true, candidateCount: 3 })).toBe("Voting has not opened yet.");
  });

  it("explains an empty roster, missing selection and unaccepted terms", () => {
    expect(voteButtonHint({ busy: false, isOpen: true, closed: false, party: "", accepted: false, candidateCount: 0 })).toBe("The candidate list is not published yet.");
    expect(voteButtonHint({ busy: false, isOpen: true, closed: false, party: "", accepted: false, candidateCount: 3 })).toBe("Select a ticket to continue.");
    expect(voteButtonHint({ busy: false, isOpen: true, closed: false, party: "APC", accepted: false, candidateCount: 3 })).toBe("Accept the terms to continue.");
  });
});

describe("submitLabel", () => {
  it("shows progress while the request is in flight", () => {
    expect(submitLabel({ busy: true, isOpen: true, closed: false, channel: "card", openDate: "26 December 2026" })).toBe("Opening secure payment…");
  });

  it("names the payment path when open", () => {
    expect(submitLabel({ busy: false, isOpen: true, closed: false, channel: "card", openDate: "26 December 2026" })).toBe("Continue to card payment");
    expect(submitLabel({ busy: false, isOpen: true, closed: false, channel: "transfer", openDate: "26 December 2026" })).toBe("Continue to transfer details");
  });

  it("explains why it cannot be pressed when not open", () => {
    expect(submitLabel({ busy: false, isOpen: false, closed: true, channel: "card", openDate: "26 December 2026" })).toBe("Poll closed");
    expect(submitLabel({ busy: false, isOpen: false, closed: false, channel: "card", openDate: "26 December 2026" })).toBe("Voting opens 26 December 2026");
  });
});

describe("buildVoteInitPayload", () => {
  it("sends a Nigerian state only when Nigeria is selected", () => {
    expect(buildVoteInitPayload({ slug: "president-2027", party: "APC", countryCode: "NG", stateCode: "LA", termsVersion: "v1", channel: "card" })).toEqual({
      election: "president-2027",
      candidate_party: "APC",
      country_code: "NG",
      state_code: "LA",
      accepted_terms: true,
      terms_version: "v1",
      channel: "card",
    });
    expect(buildVoteInitPayload({ slug: "president-2027", party: "APC", countryCode: "GH", stateCode: "LA", termsVersion: "v1", channel: "transfer" }).state_code).toBeNull();
  });

  it("sends null location fields when nothing is selected", () => {
    const payload = buildVoteInitPayload({ slug: "s", party: "APC", countryCode: "", stateCode: "", termsVersion: "v1", channel: "card" });
    expect(payload.country_code).toBeNull();
    expect(payload.state_code).toBeNull();
  });
});
