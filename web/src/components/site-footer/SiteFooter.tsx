import Link from "next/link";
import "./site-footer.styles.css";

export function SiteFooter() {
  return (
    <footer className="site-footer">
      <div className="footer-brand">THE POLLS <span>·</span> NOT INEC <span>·</span> A PUBLIC MOCK POLL</div>
      <p>The Polls is an independent mock poll. It is not INEC, not an official election, and not a scientific poll.</p>
      <nav aria-label="Footer navigation">
        <Link href="/federal">Federal races</Link>
        <Link href="/state">State races</Link>
        <Link href="/archive">Archive</Link>
        <Link href="/method">Methodology</Link>
        <Link href="/privacy">Privacy</Link>
        <Link href="/terms">Terms</Link>
      </nav>
      <small>© 2026 The Polls · Nigeria</small>
    </footer>
  );
}
