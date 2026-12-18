"use client";

import { useEffect, useState } from "react";
import { formatDuration, resolveCountdown } from "./countdown.logic";
import type { CountdownProps } from "./countdown.types";
import "./countdown.styles.css";

/**
 * Purely cosmetic countdown. The server re-checks the window at settlement, so
 * a wrong phone clock can never admit a late ballot.
 */
export function Countdown({ openAt, closeAt, isOpen, serverNow, demoMode = false }: CountdownProps) {
  const [clock, setClock] = useState<{ now: number; offset: number } | null>(null);

  useEffect(() => {
    const server = new Date(serverNow).getTime();
    const offset = Number.isFinite(server) ? server - Date.now() : 0;
    const tick = () => setClock({ now: Date.now(), offset });
    // Schedule the first tick outside the effect body to avoid a cascading render.
    const frame = window.requestAnimationFrame(tick);
    const timer = window.setInterval(tick, 1_000);
    return () => {
      window.cancelAnimationFrame(frame);
      window.clearInterval(timer);
    };
  }, [serverNow]);

  const state = resolveCountdown({
    nowMs: clock === null ? null : clock.now + clock.offset,
    openAt,
    closeAt,
    isOpen,
    demoMode,
  });

  if (state.kind === "demo") {
    return <span className="countdown countdown-demo">TEST WINDOW · NO REAL MONEY</span>;
  }
  if (state.kind === "checking") {
    return <span className="countdown">Checking poll clock…</span>;
  }
  if (state.kind === "open") {
    return (
      <span className={`countdown ${state.soon ? "countdown-soon" : ""}`}>
        Closes in {formatDuration(state.remainingMs)}
      </span>
    );
  }
  if (state.kind === "waiting") {
    return <span className="countdown">Opens in {formatDuration(state.remainingMs)}</span>;
  }
  return <span className="countdown countdown-closed">Poll closed</span>;
}
