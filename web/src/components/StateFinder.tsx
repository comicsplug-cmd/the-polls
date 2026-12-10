"use client";

import Link from "next/link";
import { useRouter } from "next/navigation";
import { FormEvent, useState } from "react";

export type FinderPoll = {
  slug: string;
  title: string;
  region: string;
  is_open: boolean;
  candidates: { party: string }[];
};

const MAX_SHOWN = 4;

function stateName(region: string) {
  return region.replace(/ State$/, "");
}

/**
 * The home page used to render every governorship card at full length. People
 * arrive knowing their state, so the home page now constrains the choice to
 * the known set of races: type part of a name and only matching ballots show.
 * The full grid lives on /state for browsing and for the count.
 */
export function StateFinder({ polls }: { polls: FinderPoll[] }) {
  const [query, setQuery] = useState("");
  const router = useRouter();

  const term = query.trim().toLowerCase();
  const matches = term
    ? polls.filter((poll) => `${poll.region} ${poll.title}`.toLowerCase().includes(term))
    : polls.filter((poll) => poll.is_open);
  const shown = matches.slice(0, MAX_SHOWN);

  const status = !term
    ? matches.length
      ? `${matches.length} governorship race${matches.length === 1 ? "" : "s"} open now`
      : "No governorship race is open yet — search to preview any ballot"
    : !matches.length
      ? `No matches for “${query.trim()}”`
      : matches.length === 1
        ? `1 match for “${query.trim()}”`
        : `Showing ${shown.length} of ${matches.length} matches for “${query.trim()}” — keep typing to narrow it down`;

  function submit(event: FormEvent<HTMLFormElement>) {
    event.preventDefault();
    if (shown.length === 1) router.push(`/election/${shown[0].slug}`);
  }

  return (
    <search className="state-finder">
      <form className="state-finder-form" role="search" aria-labelledby="state-finder-heading" onSubmit={submit}>
        <label id="state-finder-heading" htmlFor="state-finder-input">Find your state</label>
        <p className="state-finder-hint" id="state-finder-hint">
          Type the name as you say it — Lagos, Kano, Rivers. Matching ballots appear as you type.
        </p>
        <div className="state-finder-row">
          <input
            id="state-finder-input"
            name="q"
            type="search"
            value={query}
            onChange={(event) => setQuery(event.target.value)}
            placeholder="Search states"
            autoComplete="off"
            autoCorrect="off"
            autoCapitalize="none"
            spellCheck={false}
            enterKeyHint="search"
            aria-describedby="state-finder-hint state-finder-status"
          />
          <button type="submit" className="button button-dark" disabled={!shown.length}>
            Open ballot <span aria-hidden="true">→</span>
          </button>
        </div>
        <p className="state-finder-status" id="state-finder-status" role="status" aria-live="polite">{status}</p>
      </form>

      {shown.length ? (
        <ul className="state-finder-results" aria-label="Matching governorship races">
          {shown.map((poll) => (
            <li key={poll.slug}>
              <Link href={`/election/${poll.slug}`}>
                <span className="state-finder-state">{stateName(poll.region)}</span>
                <span className="state-finder-meta">{poll.candidates.length} candidate tickets</span>
                <span className={`mini-stamp${poll.is_open ? " is-open" : ""}`}>{poll.is_open ? "Open" : "Scheduled"}</span>
                <span className="state-finder-arrow" aria-hidden="true">→</span>
              </Link>
            </li>
          ))}
        </ul>
      ) : term ? (
        <p className="state-finder-empty">
          No governorship race matches “{query.trim()}”. Check the spelling, or{" "}
          <Link href="/state">browse all races</Link>.
        </p>
      ) : (
        <p className="state-finder-empty">
          Voting has not opened yet. Search to preview a ballot before it opens, or{" "}
          <Link href="/state">browse all races</Link>.
        </p>
      )}

      <Link className="button button-outline state-finder-browse" href="/state">
        Browse all {polls.length} governorship races <span aria-hidden="true">→</span>
      </Link>
    </search>
  );
}
