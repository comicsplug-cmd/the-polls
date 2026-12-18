import type { Metadata } from "next";
import Link from "next/link";
import { DegradedNotice } from "@/components/degraded-notice";
import { PollGrid, type Poll } from "@/components/poll-grid";
import { StateFinder } from "@/components/state-finder";
import type { Tally } from "@/components/live-tally";
import { getConfig, getElections, getTallies, type FeedStatus } from "@/shared/api";
import { formatShortDate } from "@/shared/format";
import "./page.styles.css";

export const metadata: Metadata = {
  alternates: { canonical: "/" },
  openGraph: { url: "/", type: "website" },
};

export default async function HomePage() {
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
  // Keep the global index so the "POLL / nn" record numbers stay stable after
  // the list is split into two sections.
  const rows = polls.map((poll, index) => ({ poll, index }));
  const presidential = rows.filter((row) => row.poll.slug.startsWith("president"));
  const governorship = rows.filter((row) => !row.poll.slug.startsWith("president"));
  // The hero CTA must never point at a ballot the visitor cannot use. Prefer
  // the presidential race when it is actually open, then any open poll, then a
  // published roster, and only then the first record.
  const openPolls = polls.filter((poll) => poll.is_open);
  const votingOpen = openPolls.length > 0;
  const featuredPoll =
    polls.find((poll) => poll.slug.startsWith("president") && poll.is_open) ||
    openPolls[0] ||
    polls.find((poll) => poll.included) ||
    polls[0];
  const closingLabel = openPolls[0] ? formatShortDate(openPolls[0].close_at) : "4 Jan";

  return <>
    <DegradedNotice status={feedStatus} />
    {config.demo_mode ? <div className="demo-banner wrap" role="status"><strong>TEST MODE</strong> Paystack test keys only. You can walk the full ballot → payment → receipt loop, but no real money moves and these counts are not a live result.</div> : null}
    <section className="hero wrap">
      <div className="hero-copy">
        <p className="eyebrow"><span className="live-dot" /> 2027 · NIGERIA</p>
        <h1>Cast your ballot.<br />Follow the <em>count.</em></h1>
        <p className="hero-deck">Choose an election, select one candidate, and follow the public standings. The Polls is an independent mock poll, not an official election.</p>
        <div className="hero-actions">
          {featuredPoll ? <Link className="button button-dark" href={`/election/${featuredPoll.slug}`}>{featuredPoll.is_open ? "Vote now" : "View the ballot"} <span aria-hidden="true">→</span></Link> : <a className="button button-dark" href="#federal">Choose a poll <span aria-hidden="true">↓</span></a>}
          <Link className="text-link" href="/method">How the count works <span aria-hidden="true">↗</span></Link>
        </div>
      </div>
      <aside className="hero-note" aria-label="Planned poll dates">
        <span className="note-index">2026 / 27</span>
        <div className="note-rule" />
        <p className="eyebrow">{votingOpen ? "POLL WINDOW OPEN" : "PLANNED POLL WINDOW"}</p>
        <strong>{votingOpen ? <>Now —<br />{closingLabel}</> : <>26 Dec —<br />04 Jan</>}</strong>
        <span className="note-year">WEST AFRICA TIME</span>
        <p className="note-copy">{votingOpen ? "Voting is open now. The public count updates as verified payments settle." : "Ballots open only after roster, payment, legal, and launch checks are complete."}</p>
      </aside>
      <div className="hero-side-label" aria-hidden="true">RECORD · 001</div>
    </section>

    <section className="trust-strip" aria-label="How participation works">
      <div><span>01</span>Choose an election</div><div><span>02</span>Pick one candidate</div><div><span>03</span>{votingOpen ? "Pay securely" : "Pay securely when open"}</div><div><span>04</span>Follow the live count</div>
    </section>

    {presidential.length ? <section className="poll-section wrap" id="federal">
      <div className="section-heading"><div><p className="eyebrow">FEDERAL RACES</p><h2>Federal elections</h2></div><p className="heading-note">The national ballot, President first. Senate and House of Representatives races are grouped with it below and will appear here as rosters are published.</p></div>
      <PollGrid rows={presidential} initialTallies={tallies} demoMode={config.demo_mode} featured />
      <div className="race-group-rows" aria-label="More federal races">
        <Link className="race-group-row" href="/federal#senate">
          <span><strong>Senate</strong><small>Senatorial district races</small></span>
          <span className="mini-stamp">Roster not published</span>
          <span className="race-group-row-arrow" aria-hidden="true">→</span>
        </Link>
        <Link className="race-group-row" href="/federal#house">
          <span><strong>House of Representatives</strong><small>Federal constituency races</small></span>
          <span className="mini-stamp">Roster not published</span>
          <span className="race-group-row-arrow" aria-hidden="true">→</span>
        </Link>
      </div>
    </section> : null}

    {governorship.length ? <section className="poll-section wrap" id="state">
      <div className="section-heading"><div><p className="eyebrow">STATE RACES</p><h2>Find your state</h2></div><p className="heading-note">{governorship.length} states hold a governorship election in the 2027 cycle, and State House of Assembly races are grouped with them. Each ballot lists its own INEC roster, so the candidates differ from state to state.</p></div>
      <StateFinder polls={governorship.map(({ poll }) => poll)} />
    </section> : null}

    <section className="manifesto-wrap">
      <div className="manifesto wrap"><p className="eyebrow">A NOTE ON THE NUMBERS</p><p className="manifesto-quote">“This is a mock poll.<br /><em>It is not the ballot box.</em>”</p><div className="manifesto-bottom"><p>Paid participation is a signal from a self-selected group. It is not representative by design, and it cannot guarantee one person, one ballot. The method and limits stay visible beside every result.</p><Link className="text-link" href="/method">See methodology <span aria-hidden="true">↗</span></Link></div></div>
    </section>

    <section className="archive-promo wrap"><div><p className="eyebrow">PERMANENT RECORD</p><h2>Every poll stays findable.</h2></div><p>When a poll closes, its final result and methodology move into the archive. The public record remains available after ballot details are detached.</p><Link className="button button-outline" href="/archive">Visit the archive <span aria-hidden="true">→</span></Link></section>
  </>;
}
