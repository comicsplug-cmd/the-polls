"use client";

import Link from "next/link";
import { useEffect, useState } from "react";
import { LiveTally, type Tally } from "@/components/LiveTally";
import { formatDate } from "@/lib/format";

export type Poll = {
  slug: string;
  title: string;
  region: string;
  election_date: string;
  open_at: string;
  close_at: string;
  included: boolean;
  roster_status: string;
  source_url: string;
  candidates: { party: string }[];
  is_open: boolean;
};

/** A poll plus its position in the full index, so "POLL / nn" stays stable. */
export type PollRow = { poll: Poll; index: number };

// Demo mode bypasses the roster gate on the server, so the pill has to bypass it
// too. It did not, and the presidential card read "ROSTER CHECK IN PROGRESS"
// directly beside a "Vote now" button.
function statusLabel(election: Poll, demoMode: boolean) {
  if (!demoMode && (!election.included || election.roster_status !== "ready")) return "ROSTER CHECK IN PROGRESS";
  return election.is_open ? (demoMode ? "OPEN · TEST BALLOT" : "OPEN · VOTE NOW") : "SCHEDULED POLL";
}

function PollCard({ poll, index, tally, demoMode }: PollRow & { tally: Tally | null; demoMode: boolean }) {
  return (
    <article className={`poll-card ${index === 0 ? "poll-card-main" : ""}`}>
      <div className="poll-card-top">
        <span className="record-number">POLL / {String(index + 1).padStart(2, "0")}</span>
        <span className={`status-pill ${poll.is_open ? "status-open" : ""}`}><span className="status-dot" />{statusLabel(poll, demoMode)}</span>
      </div>
      <p className="poll-region">{poll.region.toUpperCase()} <span>·</span> ELECTION {formatDate(poll.election_date).toUpperCase()}</p>
      <h3>{poll.title}</h3>
      <p className="poll-card-info">{poll.candidates.length ? `${poll.candidates.length} candidate tickets in the current source list` : "Candidate list is being prepared for publication"}</p>
      {/* `refresh={false}`: this grid polls `/api/tallies` once for every card,
          instead of each card owning a 30-second timer of its own. */}
      <LiveTally slug={poll.slug} initial={tally} compact refresh={false} demoMode={demoMode} />
      <div className="poll-card-footer">
        <a href={poll.source_url} target="_blank" rel="noreferrer">INEC source <span aria-hidden="true">↗</span></a>
        <Link href={`/election/${poll.slug}`}>{poll.is_open ? "Vote now" : "Open ballot"} <span aria-hidden="true">→</span></Link>
      </div>
    </article>
  );
}

/**
 * One grid, one timer.
 *
 * The home page renders every poll (29 of them). Giving each card its own poller
 * meant 29 requests per 30 seconds per open tab, all against a single SQLite
 * writer. The grid owns the only interval and distributes the result.
 */
export function PollGrid({ rows, initialTallies, featured = false, demoMode = false }: { rows: PollRow[]; initialTallies: Record<string, Tally>; featured?: boolean; demoMode?: boolean }) {
  const [tallies, setTallies] = useState(initialTallies);

  useEffect(() => {
    let mounted = true;
    const load = async () => {
      try {
        const response = await fetch("/api/tallies", { cache: "no-store" });
        if (!response.ok || !mounted) return;
        const body = (await response.json()) as { tallies?: Record<string, Tally> };
        if (body.tallies && mounted) setTallies(body.tallies);
      } catch { /* Keep the last server-rendered tallies visible. */ }
    };
    const timer = window.setInterval(load, 30_000);
    return () => { mounted = false; window.clearInterval(timer); };
  }, []);

  return (
    <div className={featured ? "poll-grid poll-grid-featured" : "poll-grid"}>
      {rows.map((row) => <PollCard key={row.poll.slug} {...row} demoMode={demoMode} tally={tallies[row.poll.slug] ?? null} />)}
    </div>
  );
}
