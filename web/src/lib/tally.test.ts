import { describe, expect, it } from "vitest";
import { leadersOf, sharePercent, sortTally, type TallyRow } from "@/lib/tally";

const row = (party: string, total: number, name = party): TallyRow => ({ party, name, total });

describe("sortTally", () => {
  it("orders by count, highest first", () => {
    const sorted = sortTally([row("AA", 2), row("BB", 9), row("CC", 5)]);
    expect(sorted.map((r) => r.party)).toEqual(["BB", "CC", "AA"]);
  });

  it("breaks ties alphabetically by party code", () => {
    const sorted = sortTally([row("ZZ", 4), row("AA", 4), row("MM", 4)]);
    expect(sorted.map((r) => r.party)).toEqual(["AA", "MM", "ZZ"]);
  });

  it("does not mutate the input array", () => {
    const input = [row("AA", 1), row("BB", 2)];
    const before = input.map((r) => r.party);
    sortTally(input);
    expect(input.map((r) => r.party)).toEqual(before);
  });

  it("keeps rows with zero counts", () => {
    expect(sortTally([row("AA", 0), row("BB", 0)])).toHaveLength(2);
  });

  it("handles an empty list", () => {
    expect(sortTally([])).toEqual([]);
  });
});

describe("leadersOf", () => {
  it("returns the single top row when it is clear", () => {
    const leaders = leadersOf(sortTally([row("AA", 7), row("BB", 3)]));
    expect(leaders.map((r) => r.party)).toEqual(["AA"]);
  });

  it("returns every row sharing the top count", () => {
    const leaders = leadersOf(sortTally([row("AA", 5), row("BB", 5), row("CC", 1)]));
    expect(leaders.map((r) => r.party)).toEqual(["AA", "BB"]);
  });

  it("declares no leader when nothing has been counted", () => {
    expect(leadersOf(sortTally([row("AA", 0), row("BB", 0)]))).toEqual([]);
  });

  it("declares no leader for an empty tally", () => {
    expect(leadersOf([])).toEqual([]);
  });
});

describe("sharePercent", () => {
  it("computes a whole-percent share", () => {
    expect(sharePercent(1, 4)).toBe(25);
    expect(sharePercent(3, 4)).toBe(75);
  });

  it("rounds to the nearest whole percent", () => {
    expect(sharePercent(1, 3)).toBe(33);
    expect(sharePercent(2, 3)).toBe(67);
  });

  it("returns 0 when nothing has been counted", () => {
    expect(sharePercent(0, 0)).toBe(0);
    expect(sharePercent(5, 0)).toBe(0);
  });

  it("gives a lone counted ballot a full 100 percent", () => {
    expect(sharePercent(1, 1)).toBe(100);
  });
});
