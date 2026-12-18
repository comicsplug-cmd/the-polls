import type { Metadata, Viewport } from "next";
import { Inter, Source_Serif_4 } from "next/font/google";
import { SiteFooter } from "@/components/site-footer";
import { SiteHeader } from "@/components/site-header";
import { SITE_DESCRIPTION, SITE_NAME, SITE_TAGLINE, SITE_URL } from "@/shared/site";
import "@/shared/styles/tokens.css";
import "@/shared/styles/base.css";
import "@/shared/styles/status.css";
import "@/shared/styles/poll-section.css";
import "@/shared/styles/election-mast.css";
import "@/shared/styles/document.css";
import "@/shared/styles/receipt-page.css";

// Self-hosted at build time, so no request leaves the origin and `font-src 'self'`
// in the CSP still holds. Previously the stacks named Inter and "Iowan Old Style"
// but loaded nothing: the body fell back to each OS default and the display face
// was Apple-only, so the two faces that define the brand differed per platform.
const sans = Inter({ subsets: ["latin"], display: "swap", variable: "--font-sans" });
const serif = Source_Serif_4({ subsets: ["latin"], weight: ["400", "500"], display: "swap", variable: "--font-serif" });

export const metadata: Metadata = {
  metadataBase: new URL(SITE_URL),
  title: { default: `${SITE_NAME} — Civic Record`, template: `%s | ${SITE_NAME}` },
  description: SITE_DESCRIPTION,
  applicationName: SITE_NAME,
  keywords: [
    "Nigeria mock poll",
    "Nigerian election poll",
    "2027 Nigeria election",
    "INEC candidate list",
    "independent public poll",
    "Nigerian governorship poll",
  ],
  authors: [{ name: SITE_NAME, url: SITE_URL }],
  creator: SITE_NAME,
  publisher: SITE_NAME,
  category: "news",
  robots: {
    index: true,
    follow: true,
    googleBot: { index: true, follow: true, "max-image-preview": "large", "max-snippet": -1, "max-video-preview": -1 },
  },
  openGraph: {
    type: "website",
    locale: "en_NG",
    url: SITE_URL,
    siteName: SITE_NAME,
    title: `${SITE_NAME} — Civic Record`,
    description: SITE_TAGLINE,
  },
  twitter: {
    card: "summary_large_image",
    title: `${SITE_NAME} — Civic Record`,
    description: SITE_TAGLINE,
  },
};

export const viewport: Viewport = { width: "device-width", initialScale: 1, viewportFit: "cover", themeColor: "#07301f" };

const siteJsonLd = {
  "@context": "https://schema.org",
  "@graph": [
    {
      "@type": "WebSite",
      "@id": `${SITE_URL}/#website`,
      url: SITE_URL,
      name: SITE_NAME,
      description: SITE_DESCRIPTION,
      inLanguage: "en-NG",
      publisher: { "@id": `${SITE_URL}/#organization` },
    },
    {
      "@type": "Organization",
      "@id": `${SITE_URL}/#organization`,
      name: SITE_NAME,
      url: SITE_URL,
      description: "An independent Nigerian mock poll. Not INEC and not an official election.",
    },
  ],
};

export default function RootLayout({ children }: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="en" className={`${sans.variable} ${serif.variable}`}>
      <body>
        <script type="application/ld+json" dangerouslySetInnerHTML={{ __html: JSON.stringify(siteJsonLd) }} />
        <div className="site-shell"><a className="skip-link" href="#main-content">Skip to content</a><div className="mock-spine" aria-hidden="true"><span>Not INEC · Independent public mock poll</span></div><SiteHeader /><main id="main-content">{children}</main><SiteFooter /></div>
      </body>
    </html>
  );
}
