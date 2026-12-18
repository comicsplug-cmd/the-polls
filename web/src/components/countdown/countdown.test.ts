import { describe, expect, it } from "vitest";
import { formatDuration, parts, resolveCountdown } from "./countdown.logic";

const OPEN = "2026-12-26T00:00:00+01:00";
const CLOSE = "2027-01-04T23:59:59+01:00";

describe("parts", () => {
  it("splits milliseconds into days, hours, minutes and seconds", () => {
    expect(parts(90_061_000)).toEqual({ days: 1, hours: 1, minutes: 1, seconds: 1 });
  });

  it("clamps negative values to zero", () => {
    expect(parts(-5_000)).toEqual({ days: 0, hours: 0, minutes: 0, seconds: 0 });
  });
});

describe("formatDuration", () => {
  it("shows days when more than a day remains", () => {
    expect(formatDuration(90_061_000)).toBe("1d 01:01:01");
  });

  it("shows only the clock when less than a day remains", () => {
    expect(formatDuration(3_723_000)).toBe("01:02:03");
  });
});

describe("resolveCountdown", () => {
  it("returns demo before anything else", () => {
    expect(resolveCountdown({ nowMs: null, openAt: OPEN, closeAt: CLOSE, isOpen: false, demoMode: true })).toEqual({ kind: "demo" });
  });

  it("returns checking until the client clock is measured", () => {
    expect(resolveCountdown({ nowMs: null, openAt: OPEN, closeAt: CLOSE, isOpen: false })).toEqual({ kind: "checking" });
  });

  it("counts down to close while the poll is open", () => {
    const state = resolveCountdown({ nowMs: Date.parse("2027-01-04T20:00:00+01:00"), openAt: OPEN, closeAt: CLOSE, isOpen: true });
    expect(state.kind).toBe("open");
    if (state.kind === "open") {
      expect(state.remainingMs).toBe(4 * 3_600_000 - 1_000);
      expect(state.soon).toBe(false);
    }
  });

  it("marks a poll closing within the hour as soon", () => {
    const state = resolveCountdown({ nowMs: Date.parse("2027-01-04T23:30:00+01:00"), openAt: OPEN, closeAt: CLOSE, isOpen: true });
    expect(state).toMatchObject({ kind: "open", soon: true });
  });

  it("counts down to open before the scheduled opening", () => {
    const state = resolveCountdown({ nowMs: Date.parse("2026-12-25T23:00:00+01:00"), openAt: OPEN, closeAt: CLOSE, isOpen: false });
    expect(state).toMatchObject({ kind: "waiting", remainingMs: 3_600_000 });
  });

  it("reports closed after the close deadline", () => {
    const state = resolveCountdown({ nowMs: Date.parse("2027-01-05T00:00:00+01:00"), openAt: OPEN, closeAt: CLOSE, isOpen: false });
    expect(state).toEqual({ kind: "closed" });
  });
});
