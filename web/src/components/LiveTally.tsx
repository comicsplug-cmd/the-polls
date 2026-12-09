"use client";

import { useEffect, useState } from "react";
import { ShareResult } from "@/components/ShareResult";
import { leadersOf, sharePercent, sortTally } from "@/lib/tally";

export type Tally = {
  election: string;
  total_counted: number;
  /** When the tally data last changed; null when nothing has been counted. */
  updated_at: string | null;
  preview_only?: boolean;
  results: { party: string; name: string; running_mate?: string | null; total: number }[];
};

export function LiveTally({ slug, initial, compact = false, refresh = true, demoMode = false }: { slug: string; initial: Tally | null; compact?: boolean; refresh?: boolean; demoMode?: boolean }) {
  const [polled, setPolled] = useState<Tally | null>(null);
  const [updated, setUpdated] = useState(false);
  const headingId = `tally-heading-${slug.replace(/[^a-z0-9-]/gi, "-")}`;

  useEffect(() => {
    if (!refresh) return;
    let stillMounted = true;
    const load = async () => {
      try {
        const response = await fetch(`/api/elections/${encodeURIComponent(slug)}/tally`, { cache: "no-store" });
        if (response.ok && stillMounted) {
          setPolled(await response.json());
          setUpdated(true);
        }
      } catch { /* Keep the last server-rendered tally visible. */ }
    };
    const timer = window.setInterval(load, 30_000);
    return () => { stillMounted = false; window.clearInterval(timer); };
  }, [slug, refresh]);

  // When a parent owns the refresh (the home grid polls `/api/tallies` once for
  // every card), render its value directly. Holding it in local state would
  // shadow every update the parent sends.
  const tally = refresh ? (polled ?? initial) : initial;

  if (!tally) return <p className="muted">Standings are temporarily unavailable.</p>;

  const sorted = sortTally(tally.results);
  const leaders = leadersOf(sorted);
  const shown = compact ? sorted.slice(0, 4) : sorted;
  const hiddenCount = sorted.length - shown.length;
  // With nothing counted every bar is 0% wide, which looks identical to data that
  // failed to arrive. `is-empty` suppresses the bars so the zero state reads as
  // "no votes yet" rather than as a broken panel.
  const isEmpty = tally.total_counted === 0;

  // A question is the wrong heading when the answer is "nobody yet". At zero the
  // panel shows the roster, so the heading describes what is actually on screen.
  const heading = isEmpty
    ? (compact ? "Candidate tickets" : "Not counted yet")
    : tally.preview_only
      ? "Preview standings"
      : compact
        ? "Who's leading?"
        : "Live standings";

  const caption = tally.preview_only
    ? "Read-only showcase · no payments or live counts"
    : updated
      ? "Updated moments ago"
      : isEmpty
        ? "Waiting for the first verified ballot."
        : refresh
          ? "Server-rendered count · refreshes every 30 seconds"
          : "Refreshes every 30 seconds";

  return (
    <section className={`tally-section ${compact ? "tally-compact" : ""} ${isEmpty ? "is-empty" : ""}`} aria-labelledby={headingId}>
      <div className="section-heading tally-heading">
        <div><p className="eyebrow">{isEmpty ? "ON THE BALLOT" : compact ? "POLL STANDINGS" : "THE COUNT"}</p><h2 id={headingId}>{heading}</h2></div>
        {isEmpty ? null : <p className="count-total"><strong>{tally.total_counted.toLocaleString("en-NG")}</strong><span>counted ballots</span></p>}
      </div>

      {isEmpty ? (
        <div className="tally-empty">
          <p className="tally-empty-line">
            No ballots counted yet. {compact ? (demoMode ? "The test ballot is open." : "Voting has not opened.") : "Verified payments appear here as they settle."}
          </p>
          {shown.length ? (
            <ol className="roster-preview" aria-label="Candidate tickets">
              {shown.map((row) => (
                <li key={row.party}>
                  <span className="party-tag">{row.party}</span>
                  <span className="candidate-tally-name">{row.name}</span>
                </li>
              ))}
            </ol>
          ) : <p className="empty-tally">The roster will appear here once it is published.</p>}
          {compact && hiddenCount > 0 ? <p className="tally-more">{sorted.length} tickets on the ballot</p> : null}
        </div>
      ) : shown.length ? (
        <ol className="tally-list" aria-label="Candidate standings">
          {shown.map((row) => {
            const share = sharePercent(row.total, tally.total_counted);
            const isLeader = leaders.some((leader) => leader.party === row.party);
            return (
              <li className={`tally-row ${isLeader ? "tally-row-leader" : ""}`} key={row.party}>
                <div className="tally-label">
                  <span className="party-tag">{row.party}</span>
                  <span className="candidate-tally-name">{row.name}{isLeader ? <small className="leader-mark">LEADING</small> : null}</span>
                  <strong>{row.total.toLocaleString("en-NG")}</strong>
                  {!compact ? <span className="tally-share">{share}%</span> : null}
                </div>
                <div className="bar-track" role="img" aria-label={`${row.name}, ${row.total} counted ballots, ${share} percent${isLeader ? ", currently leading" : ""}`}>
                  <span className="bar-fill" style={{ width: `${share}%` }} />
                </div>
              </li>
            );
          })}
        </ol>
      ) : <p className="empty-tally">The roster will appear here once it is published.</p>}

      {compact && !isEmpty && hiddenCount > 0 ? <p className="tally-more">Showing the top {shown.length} of {sorted.length} tickets</p> : null}
      {!compact && !isEmpty ? <ShareResult title={tally.election} totalCounted={tally.total_counted} rows={sorted} /> : null}
      <p className="tally-caption" aria-live="polite">{caption}</p>
    </section>
  );
}
