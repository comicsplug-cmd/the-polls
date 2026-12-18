import type { Metadata } from "next";
import Link from "next/link";
import { DegradedNotice } from "@/components/degraded-notice";
import { PollGrid, type Poll } from "@/components/poll-grid";
import { RaceGroupCard } from "@/components/race-group-card";
import type { Tally } from "@/components/live-tally";
import { getConfig, getElections, getTallies, type FeedStatus } from "@/shared/api";

export const metadata: Metadata = {
  title: "Federal mock polls",
  description:
    "Federal races in this independent mock poll: President, Senate and House of Representatives. Not INEC and not official elections.",
  alternates: { canonical: "/federal" },
  openGraph: { url: "/federal", type: "website" },
};

/**
 * The federal group. The presidential race has a published roster; Senate and
 * House of Representatives races are grouped here before their rosters exist,
 * so the taxonomy is settled before the data is.
 */
export default async function FederalPage() {
  const [pollsFeed, configFeed, talliesFeed] = await Promise.all([
    getElections<Poll>(),
    getConfig(),
    getTallies<Tally>(),
  ]);
  const polls = pollsFeed.data;
  const config = configFeed.data;
  const tallies = talliesFeed.data;
  const statuses = [pollsFeed.status, configFeed.status, talliesFeed.status];
  const feedStatus: FeedStatus = statuses.includes("error")
    ? "error"
    : statuses.includes("unreachable")
      ? "unreachable"
      : "live";

  const presidential = polls
    .map((poll, index) => ({ poll, index }))
    .filter((row) => row.poll.slug.startsWith("president"));

  return <>
    <DegradedNotice status={feedStatus} />
    {config.demo_mode ? <div className="demo-banner wrap" role="status"><strong>TEST MODE</strong> Paystack test keys only. You can walk the full ballot → payment → receipt loop, but no real money moves and these counts are not a live result.</div> : null}

    <section className="election-mast wrap">
      <Link className="back-link" href="/">← All polls</Link>
      <p className="eyebrow">FEDERAL RACES · NATIONAL</p>
      <h1>Federal elections</h1>
      <p className="election-subtitle">
        The national ballot: President, Senate and House of Representatives. Only the presidential race has a published roster in this mock poll so far.
      </p>
    </section>

    {presidential.length ? <section className="poll-section wrap" id="president">
      <div className="section-heading">
        <div><p className="eyebrow">ONE NATIONAL RACE</p><h2>President</h2></div>
        <p className="heading-note">The single national contest. Open the ballot to review all {presidential[0].poll.candidates.length} candidate tickets, make a selection, and follow the count.</p>
      </div>
      <PollGrid rows={presidential} initialTallies={tallies} demoMode={config.demo_mode} featured />
    </section> : null}

    <RaceGroupCard
      id="senate"
      eyebrow="FEDERAL · SENATE"
      title="Senate"
      heading="Senate races are not on the ballot yet"
    >
      <p>
        Senatorial district races will be listed here district by district, each with its own
        candidate tickets, once their rosters are published and checked. Nothing here can be voted on yet.
      </p>
    </RaceGroupCard>

    <RaceGroupCard
      id="house"
      eyebrow="FEDERAL · HOUSE OF REPRESENTATIVES"
      title="House of Representatives"
      heading="House races are not on the ballot yet"
    >
      <p>
        Federal constituency races will be listed here constituency by constituency, each with its own
        candidate tickets, once their rosters are published and checked. Nothing here can be voted on yet.
      </p>
    </RaceGroupCard>
  </>;
}
