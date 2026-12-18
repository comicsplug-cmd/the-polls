import { describe, expect, it } from "vitest";
import { SHARE_WATERMARK, formatShareText } from "./share-result.logic";

const rows = [
  { party: "APC", name: "Tinubu Bola Ahmed", total: 9 },
  { party: "PDP", name: "Onor Sandy Ojang", total: 5 },
  { party: "LP", name: "Okereke Sunday Chibuzo", total: 4 },
  { party: "ADC", name: "Abubakar Atiku", total: 2 },
];

describe("formatShareText", () => {
  it("leads with the poll title", () => {
    const text = formatShareText({ title: "President of Nigeria", totalCounted: 20, rows });
    expect(text.startsWith("President of Nigeria — The Polls")).toBe(true);
  });

  it("lists the counted total", () => {
    const text = formatShareText({ title: "T", totalCounted: 20, rows });
    expect(text).toContain("20 ballots counted");
  });

  it("uses the singular for a single ballot", () => {
    const text = formatShareText({ title: "T", totalCounted: 1, rows: [rows[0]] });
    expect(text).toContain("1 ballot counted");
    expect(text).not.toContain("1 ballots");
  });

  it("computes whole-percent shares", () => {
    const text = formatShareText({ title: "T", totalCounted: 20, rows });
    expect(text).toContain("APC · Tinubu Bola Ahmed — 9 (45%)");
    expect(text).toContain("PDP · Onor Sandy Ojang — 5 (25%)");
  });

  it("lists three candidates by default and counts the rest", () => {
    const text = formatShareText({ title: "T", totalCounted: 20, rows });
    expect(text).toContain("APC");
    expect(text).toContain("PDP");
    expect(text).toContain("LP");
    expect(text).not.toContain("ADC");
    expect(text).toContain("+1 more on the site");
  });

  it("honours a custom limit", () => {
    const text = formatShareText({ title: "T", totalCounted: 20, rows, limit: 1 });
    expect(text).toContain("APC");
    expect(text).not.toContain("PDP");
    expect(text).toContain("+3 more on the site");
  });

  it("does not add a 'more' line when everything fits", () => {
    const text = formatShareText({ title: "T", totalCounted: 20, rows, limit: 10 });
    expect(text).not.toContain("more on the site");
  });

  it("says nothing is counted yet instead of showing zeroes", () => {
    const text = formatShareText({ title: "T", totalCounted: 0, rows });
    expect(text).toContain("No ballots counted yet.");
    expect(text).not.toContain("(0%)");
  });

  it("includes the url when given", () => {
    const text = formatShareText({ title: "T", totalCounted: 20, rows, url: "https://example.test/e/1" });
    expect(text).toContain("https://example.test/e/1");
  });

  it("always carries the NOT INEC watermark, even with no ballots", () => {
    expect(formatShareText({ title: "T", totalCounted: 20, rows })).toContain(SHARE_WATERMARK);
    expect(formatShareText({ title: "T", totalCounted: 0, rows })).toContain(SHARE_WATERMARK);
  });

  it("ends with the watermark, so a truncated share still shows it last", () => {
    const text = formatShareText({ title: "T", totalCounted: 20, rows });
    expect(text.split("\n").at(-1)).toBe(SHARE_WATERMARK);
  });
});
