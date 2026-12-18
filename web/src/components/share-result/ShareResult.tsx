"use client";

import { useState } from "react";
import { formatShareText } from "./share-result.logic";
import type { ShareRow } from "./share-result.types";
import "./share-result.styles.css";

type Props = {
  title: string;
  totalCounted: number;
  rows: readonly ShareRow[];
};

type State = "idle" | "copied" | "error";

/**
 * Shares the current tally.
 *
 * Uses the native share sheet where the browser has one (mobile), otherwise
 * copies the same text to the clipboard. A cancelled share sheet is not an
 * error, so it is swallowed rather than surfaced.
 */
export function ShareResult({ title, totalCounted, rows }: Props) {
  const [state, setState] = useState<State>("idle");

  async function share() {
    const url = typeof window === "undefined" ? undefined : window.location.href;
    const text = formatShareText({ title, totalCounted, rows, url });

    try {
      if (typeof navigator !== "undefined" && typeof navigator.share === "function") {
        await navigator.share({ title: `${title} — The Polls`, text, url });
        return;
      }
      await navigator.clipboard.writeText(text);
      setState("copied");
      window.setTimeout(() => setState("idle"), 2500);
    } catch (error) {
      // AbortError means the user dismissed the share sheet: not a failure.
      if (error instanceof Error && error.name === "AbortError") return;
      setState("error");
      window.setTimeout(() => setState("idle"), 4000);
    }
  }

  const label = state === "copied" ? "Copied to clipboard" : state === "error" ? "Could not copy" : "Share these results";

  return (
    <div className="share-result">
      <button type="button" className="button button-outline" onClick={share}>
        <span aria-hidden="true">↗</span> {state === "idle" ? "Share these results" : label}
      </button>
      <p className="share-note" aria-live="polite">
        {state === "copied"
          ? "The count, the link, and the NOT INEC disclaimer are on your clipboard."
          : state === "error"
            ? "Your browser blocked the clipboard. Copy the address bar instead."
            : "Shares the current count with the method disclaimer attached."}
      </p>
    </div>
  );
}
