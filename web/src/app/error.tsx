"use client";

import Link from "next/link";

/**
 * Route-level error boundary.
 *
 * Without one, a server component that throws — a malformed seed date reaching
 * `Intl.DateTimeFormat`, or an API that fails mid-render — produced an unbranded
 * Next.js error page with no way back into the site.
 */
export default function ErrorBoundary({ error, reset }: { error: Error & { digest?: string }; reset: () => void }) {
  return <section className="document-page wrap">
    <p className="eyebrow">SOMETHING WENT WRONG</p>
    <h1>That page could not be rendered.</h1>
    <p className="document-lead">The count service may be unreachable, or a poll record may be malformed. Nothing about an existing ballot or receipt has changed.</p>
    <p className="muted">Reference: {error.digest || "no digest"}</p>
    <div className="receipt-actions">
      <button type="button" className="button button-dark" onClick={reset}>Try again</button>
      <Link href="/" className="text-link">Back to The Polls</Link>
    </div>
  </section>;
}
