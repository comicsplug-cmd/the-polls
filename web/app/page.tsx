import Link from "next/link";
import { DegradedNotice } from "@/components/DegradedNotice";
import { LiveTally, type Tally } from "@/components/LiveTally";
import { formatDate, getConfig, getElections, getTally, type FeedStatus } from "@/lib/api";

type Election = {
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

function statusLabel(election: Election) {
  if (!election.included || election.roster_status !== "ready") return "ROSTER CHECK IN PROGRESS";
  return election.is_open ? "OPEN · VOTE NOW" : "SCHEDULED POLL";
}

export default async function HomePage() {
  const [pollsFeed, configFeed] = await Promise.all([getElections<Election>(), getConfig()]);
  const polls = pollsFeed.data;
  const config = configFeed.data;
  const tallyFeeds = await Promise.all(polls.map((poll) => getTally<Tally>(poll.slug)));
  const tallies = tallyFeeds.map((feed) => feed.data);
  const statuses = [pollsFeed.status, configFeed.status, ...tallyFeeds.map((feed) => feed.status)];
  const feedStatus: FeedStatus = statuses.includes("error")
    ? "error"
    : statuses.includes("unreachable")
      ? "unreachable"
      : "live";
  // Keep the global index so the "POLL / nn" record numbers stay stable after
  // the list is split into two sections.
  const rows = polls.map((poll, index) => ({ poll, tally: tallies[index], index }));
  const presidential = rows.filter((row) => row.poll.slug.startsWith("president"));
  const governorship = rows.filter((row) => !row.poll.slug.startsWith("president"));
  const featuredPoll = polls.find((poll) => poll.included) || polls[0];

  const card = ({ poll, tally, index }: (typeof rows)[number]) => (
    <article className={`poll-card ${index === 0 ? "poll-card-main" : ""}`} key={poll.slug}>
      <div className="poll-card-top"><span className="record-number">POLL / {String(index + 1).padStart(2, "0")}</span><span className={`status-pill ${poll.is_open ? "status-open" : ""}`}><span className="status-dot" />{statusLabel(poll)}</span></div>
      <p className="poll-region">{poll.region.toUpperCase()} <span>·</span> ELECTION {formatDate(poll.election_date).toUpperCase()}</p>
      <h3>{poll.title}</h3>
      <p className="poll-card-info">{poll.candidates.length ? `${poll.candidates.length} candidate tickets in the current source list` : "Candidate list is being prepared for publication"}</p>
      <LiveTally slug={poll.slug} initial={tally} compact />
      <div className="poll-card-footer"><a href={poll.source_url} target="_blank" rel="noreferrer">INEC source <span aria-hidden="true">↗</span></a><Link href={`/election/${poll.slug}`}>{poll.is_open ? "Vote now" : "Open ballot"} <span aria-hidden="true">→</span></Link></div>
    </article>
  );

  return <>
    <DegradedNotice status={feedStatus} />
    {config.demo_mode ? <div className="demo-banner wrap" role="status"><strong>TEST MODE</strong> Paystack test keys only. You can walk the full ballot → payment → receipt loop, but no real money moves and these counts are not a live result.</div> : null}
    <section className="hero wrap">
      <div className="hero-copy">
        <p className="eyebrow"><span className="live-dot" /> 2027 · NIGERIA</p>
        <h1>Cast your ballot.<br />Follow the <em>count.</em></h1>
        <p className="hero-deck">Choose an election, select one candidate, and follow the public standings. The Polls is an independent mock poll, not an official election.</p>
        <div className="hero-actions">
          {featuredPoll ? <Link className="button button-dark" href={`/election/${featuredPoll.slug}`}>View the ballot <span aria-hidden="true">→</span></Link> : <a className="button button-dark" href="#presidential">Choose a poll <span aria-hidden="true">↓</span></a>}
          <Link className="text-link" href="/method">How the count works <span aria-hidden="true">↗</span></Link>
        </div>
      </div>
      <aside className="hero-note" aria-label="Planned poll dates">
        <span className="note-index">2026 / 27</span>
        <div className="note-rule" />
        <p className="eyebrow">PLANNED POLL WINDOW</p>
        <strong>26 Dec —<br />04 Jan</strong>
        <span className="note-year">WEST AFRICA TIME</span>
        <p className="note-copy">Ballots open only after roster, payment, legal, and launch checks are complete.</p>
      </aside>
      <div className="hero-side-label" aria-hidden="true">RECORD · 001</div>
    </section>

    <section className="trust-strip" aria-label="How participation works">
      <div><span>01</span>Choose an election</div><div><span>02</span>Pick one candidate</div><div><span>03</span>Pay securely when open</div><div><span>04</span>Follow the live count</div>
    </section>

    {presidential.length ? <section className="poll-section wrap" id="presidential">
      <div className="section-heading"><div><p className="eyebrow">ONE NATIONAL RACE</p><h2>Presidential</h2></div><p className="heading-note">The single national contest. Open the ballot to review all {presidential[0].poll.candidates.length} candidate tickets, make a selection, and follow the count.</p></div>
      <div className="poll-grid poll-grid-featured">{presidential.map(card)}</div>
    </section> : null}

    {governorship.length ? <section className="poll-section wrap" id="governorship">
      <div className="section-heading"><div><p className="eyebrow">STATE BY STATE</p><h2>Governorship</h2></div><p className="heading-note">{governorship.length} states hold a governorship election in the 2027 cycle. Each ballot lists its own INEC roster, so the candidates differ from state to state.</p></div>
      <nav className="region-jump" aria-label="Jump to a state">
        {governorship.map(({ poll }) => <Link key={poll.slug} href={`/election/${poll.slug}`}>{poll.region.replace(/ State$/, "")}</Link>)}
      </nav>
      <div className="poll-grid">{governorship.map(card)}</div>
      <p className="poll-section-note">Anambra, Bayelsa, Edo, Ekiti, Imo, Kogi, Ondo and Osun hold off-cycle governorship elections and are not part of the 2027 general election. No National or State Assembly polls are offered.</p>
    </section> : null}

    <section className="manifesto-wrap">
      <div className="manifesto wrap"><p className="eyebrow">A NOTE ON THE NUMBERS</p><p className="manifesto-quote">“This is a mock poll.<br /><em>It is not the ballot box.</em>”</p><div className="manifesto-bottom"><p>Paid participation is a signal from a self-selected group. It is not representative by design, and it cannot guarantee one person, one ballot. The method and limits stay visible beside every result.</p><Link className="text-link" href="/method">See methodology <span aria-hidden="true">↗</span></Link></div></div>
    </section>

    <section className="archive-promo wrap"><div><p className="eyebrow">PERMANENT RECORD</p><h2>Every poll stays findable.</h2></div><p>When a poll closes, its final result and methodology move into the archive. The public record remains available after ballot details are detached.</p><Link className="button button-outline" href="/archive">Visit the archive <span aria-hidden="true">→</span></Link></section>
  </>;
}
