import type { Metadata, Viewport } from "next";
import { Inter, Source_Serif_4 } from "next/font/google";
import { SiteFooter } from "@/components/SiteFooter";
import { SiteHeader } from "@/components/SiteHeader";
import "./globals.css";

// Self-hosted at build time, so no request leaves the origin and `font-src 'self'`
// in the CSP still holds. Previously the stacks named Inter and "Iowan Old Style"
// but loaded nothing: the body fell back to each OS default and the display face
// was Apple-only, so the two faces that define the brand differed per platform.
const sans = Inter({ subsets: ["latin"], display: "swap", variable: "--font-sans" });
const serif = Source_Serif_4({ subsets: ["latin"], weight: ["400", "500"], display: "swap", variable: "--font-serif" });

export const metadata: Metadata = {
  title: { default: "The Polls — Civic Record", template: "%s | The Polls" },
  description: "A public record of Nigerian mock polls. Independent, candidate records sourced from INEC, and transparent about the method.",
  openGraph: { title: "The Polls — Civic Record", description: "Independent Nigerian mock polls and public results.", type: "website" },
  twitter: { card: "summary", title: "The Polls — Civic Record", description: "Independent Nigerian mock polls and public results." },
};

export const viewport: Viewport = { width: "device-width", initialScale: 1, themeColor: "#f3f0e8" };

export default function RootLayout({ children }: Readonly<{ children: React.ReactNode }>) {
  return (
    <html lang="en" className={`${sans.variable} ${serif.variable}`}>
      <body><div className="site-shell"><div className="mock-spine" aria-hidden="true"><span>Not INEC · Independent public mock poll</span></div><SiteHeader /><main>{children}</main><SiteFooter /></div></body>
    </html>
  );
}
