import type { ReactNode } from "react";
import "./race-group-card.styles.css";

/**
 * A grouped race category with no published roster yet (Senate, House of
 * Representatives, State House of Assembly). The group exists in the
 * navigation so the taxonomy is honest about what this mock poll will hold;
 * the card says plainly that nothing here can be voted on.
 */
export function RaceGroupCard({
  id,
  eyebrow,
  title,
  heading,
  children,
}: {
  id: string;
  eyebrow: string;
  title: string;
  heading: string;
  children: ReactNode;
}) {
  return (
    <section className="poll-section wrap race-group-section" id={id} aria-labelledby={`${id}-heading`}>
      <div className="section-heading">
        <div><p className="eyebrow">{eyebrow}</p><h2 id={`${id}-heading`}>{title}</h2></div>
      </div>
      <article className="race-group-card">
        <div className="race-group-card-top">
          <span className="record-number">{eyebrow}</span>
          <span className="status-pill"><span className="status-dot" />Roster not published</span>
        </div>
        <h3>{heading}</h3>
        {children}
      </article>
    </section>
  );
}
