import type { Metadata } from "next";
import Link from "next/link";
import { DegradedNotice } from "@/components/degraded-notice";
import { PollGrid, type Poll } from "@/components/poll-grid";
import { RaceGroupCard } from "@/components/race-group-card";
import type { Tally } from "@/components/live-tally";
import { getConfig, getElections, getTallies, type FeedStatus } from "@/shared/api";

export const metadata: Metadata = {
  title: "State mock polls",
  description:
    "State races in this independent mock poll: governorship races state by state, with State House of Assembly races grouped here. Not INEC and not official elections.",
  alternates: { canonical: "/state" },
  openGraph: { url: "/state", type: "website" },
};

/**
 * The state group. Governorship is the published grid; State House of
 * Assembly races are grouped here before their rosters exist, so the taxonomy
 * is settled before the data is.
 */
export default async function StatePage() {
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

  const governorship = polls
    .map((poll, index) => ({ poll, index }))
    .filter((row) => !row.poll.slug.startsWith("president"));

  return <>
    <DegradedNotice status={feedStatus} />
    {config.demo_mode ? <div className="demo-banner wrap" role="status"><strong>TEST MODE</strong> Paystack test keys only. You can walk the full ballot → payment → receipt loop, but no real money moves and these counts are not a live result.</div> : null}

    <section className="election-mast wrap">
      <Link className="back-link" href="/#state">← Find your state</Link>
      <p className="eyebrow">STATE RACES</p>
      <h1>State elections</h1>
      <p className="election-subtitle">
        Governorship races state by state, with State House of Assembly races grouped here. Each ballot lists its own INEC roster, so the candidates differ from state to state.
      </p>
    </section>

    <RaceGroupCard
      id="assembly"
      eyebrow="STATE · STATE HOUSE OF ASSEMBLY"
      title="State House of Assembly"
      heading="State assembly races are not on the ballot yet"
    >
      <p>
        State assembly races will be listed here state by state, each with its own candidate
        tickets, once their rosters are published and checked. Nothing here can be voted on yet.
      </p>
    </RaceGroupCard>

    {governorship.length ? <section className="poll-section wrap" id="governorship-races">
      <div className="section-heading">
        <div><p className="eyebrow">STATE BY STATE</p><h2>Governorship</h2></div>
        <p className="heading-note">{governorship.length} states hold a governorship election in the 2027 cycle.</p>
      </div>
      <nav className="region-jump" aria-label="Jump to a state">
        {governorship.map(({ poll }) => <Link key={poll.slug} href={`/election/${poll.slug}`}>{poll.region.replace(/ State$/, "")}</Link>)}
      </nav>
      <PollGrid rows={governorship} initialTallies={tallies} demoMode={config.demo_mode} />
      <p className="poll-section-note">Anambra, Bayelsa, Edo, Ekiti, Imo, Kogi, Ondo and Osun hold off-cycle governorship elections and are not part of the 2027 general election. National Assembly races (Senate and House of Representatives) are grouped under Federal elections.</p>
    </section> : null}
  </>;
}
