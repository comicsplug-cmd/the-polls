import Link from "next/link";

/**
 * Shown when a route calls `notFound()` — for example a poll slug that no longer
 * exists. It keeps the reader inside the site and offers the two things that
 * actually resolve the situation: the poll index and the ballot lookup.
 */
export default function NotFound() {
  return <section className="document-page wrap">
    <p className="eyebrow">NOT FOUND</p>
    <h1>That record is not here.</h1>
    <p className="document-lead">The poll or page may have been renamed, or the link may be incomplete. Nothing about an existing ballot or receipt has changed.</p>
    <div className="receipt-actions">
      <Link href="/" className="button button-dark">All polls</Link>
      <Link href="/find" className="text-link">Find a receipt →</Link>
    </div>
  </section>;
}
