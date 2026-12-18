import { describe, expect, it } from "vitest";
import { MAX_SHOWN, buildStatus, matchPolls, stateName } from "./state-finder.logic";
import type { FinderPoll } from "./state-finder.types";

const poll = (region: string, isOpen = false): FinderPoll => ({
  slug: region.toLowerCase().replace(/\s+/g, "-"),
  title: `${region} Governorship`,
  region,
  is_open: isOpen,
  candidates: [],
});

const POLLS = [poll("Lagos State", true), poll("Kano State"), poll("Cross River State"), poll("Rivers State")];

describe("stateName", () => {
  it("drops the trailing State suffix", () => {
    expect(stateName("Lagos State")).toBe("Lagos");
    expect(stateName("Cross River State")).toBe("Cross River");
  });

  it("leaves a region without the suffix alone", () => {
    expect(stateName("Nigeria")).toBe("Nigeria");
  });
});

describe("matchPolls", () => {
  it("lists open polls when the query is empty", () => {
    expect(matchPolls(POLLS, "  ").map((p) => p.region)).toEqual(["Lagos State"]);
  });

  it("matches a state name case-insensitively", () => {
    expect(matchPolls(POLLS, "lagos").map((p) => p.region)).toEqual(["Lagos State"]);
  });

  it("matches partial words", () => {
    expect(matchPolls(POLLS, "kan").map((p) => p.region)).toEqual(["Kano State"]);
  });

  it("returns nothing for an unknown state", () => {
    expect(matchPolls(POLLS, "Atlantis")).toEqual([]);
  });
});

describe("buildStatus", () => {
  it("reports how many races are open when there is no query", () => {
    expect(buildStatus("", 1, 1)).toBe("1 governorship race open now");
    expect(buildStatus("", 3, 3)).toBe("3 governorship races open now");
    expect(buildStatus("", 0, 0)).toBe("No governorship race is open yet — search to preview any ballot");
  });

  it("reports no matches for a typed query", () => {
    expect(buildStatus("  Atlantis ", 0, 0)).toBe("No matches for “Atlantis”");
  });

  it("reports a single match", () => {
    expect(buildStatus("Lagos", 1, 1)).toBe("1 match for “Lagos”");
  });

  it("reports the shown slice when several match", () => {
    expect(buildStatus("River", 5, MAX_SHOWN)).toBe("Showing 4 of 5 matches for “River” — keep typing to narrow it down");
  });
});
