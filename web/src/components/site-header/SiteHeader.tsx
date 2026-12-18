import Link from "next/link";
import "./site-header.styles.css";

export function SiteHeader() {
  return (
    <header className="site-header">
      <Link className="brand" href="/" aria-label="The Polls home">
        <svg className="brand-seal" viewBox="0 0 64 64" aria-hidden="true" focusable="false">
          <defs><path id="brand-seal-arc" d="M32 32 m-22 0 a22 22 0 1 1 44 0 a22 22 0 1 1 -44 0" /></defs>
          <circle cx="32" cy="32" r="30" fill="none" stroke="currentColor" strokeWidth="2" />
          <circle cx="32" cy="32" r="16.5" fill="none" stroke="currentColor" strokeWidth="1.25" />
          <text className="brand-seal-text"><textPath href="#brand-seal-arc">THE POLLS &#183; PUBLIC RECORD &#183; </textPath></text>
          <text className="brand-seal-initial" x="32" y="39" textAnchor="middle">P</text>
        </svg>
        <span>THE POLLS<span className="brand-sub">NOT INEC · MOCK POLL</span></span>
      </Link>
      <nav aria-label="Main navigation" className="main-nav">
        <Link href="/#federal">Polls</Link>
        <Link href="/federal">Federal</Link>
        <Link href="/state">State</Link>
        <Link href="/method">Method</Link>
        <Link href="/find">Find receipt</Link>
        <Link href="/archive">Archive</Link>
      </nav>
    </header>
  );
}
