import type { CountdownState } from "./countdown.types";

export function parts(ms: number) {
  const total = Math.max(0, Math.floor(ms / 1000));
  const days = Math.floor(total / 86_400);
  const hours = Math.floor((total % 86_400) / 3_600);
  const minutes = Math.floor((total % 3_600) / 60);
  const seconds = total % 60;
  return { days, hours, minutes, seconds };
}

export function formatDuration(ms: number) {
  const { days, hours, minutes, seconds } = parts(ms);
  const clock = `${String(hours).padStart(2, "0")}:${String(minutes).padStart(2, "0")}:${String(seconds).padStart(2, "0")}`;
  return days > 0 ? `${days}d ${clock}` : clock;
}

/**
 * Resolve what the clock should show. Purely cosmetic: the server re-checks
 * the window at settlement, so a wrong phone clock can never admit a late
 * ballot. `nowMs` is null until the client has measured its offset from
 * `serverNow`.
 */
export function resolveCountdown(input: {
  nowMs: number | null;
  openAt: string;
  closeAt: string;
  isOpen: boolean;
  demoMode?: boolean;
}): CountdownState {
  if (input.demoMode) return { kind: "demo" };
  if (input.nowMs === null) return { kind: "checking" };

  const open = new Date(input.openAt).getTime();
  const close = new Date(input.closeAt).getTime();
  const serverTime = input.nowMs;

  // An early launch opens before the published `open_at`. When the server says
  // the poll is open, the useful clock is the close deadline, not a countdown to
  // a date that has already been bypassed.
  if (input.isOpen && serverTime <= close) {
    const remainingMs = close - serverTime;
    return { kind: "open", remainingMs, soon: remainingMs < 3_600_000 };
  }
  if (serverTime < open) {
    return { kind: "waiting", remainingMs: open - serverTime };
  }
  return { kind: "closed" };
}
