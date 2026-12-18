import type { MetadataRoute } from "next";
import { previewElections } from "@/shared/preview-data";
import { absoluteUrl } from "@/shared/site";

/**
 * The public index. `/find` and `/admin` are deliberately absent: both are
 * private or receipt-scoped and carry `noindex`.
 */
export default function sitemap(): MetadataRoute.Sitemap {
  const staticRoutes: MetadataRoute.Sitemap = [
    { url: absoluteUrl("/"), changeFrequency: "hourly", priority: 1 },
    { url: absoluteUrl("/federal"), changeFrequency: "hourly", priority: 0.9 },
    { url: absoluteUrl("/state"), changeFrequency: "hourly", priority: 0.8 },
    { url: absoluteUrl("/method"), changeFrequency: "monthly", priority: 0.7 },
    { url: absoluteUrl("/archive"), changeFrequency: "weekly", priority: 0.6 },
    { url: absoluteUrl("/privacy"), changeFrequency: "yearly", priority: 0.3 },
    { url: absoluteUrl("/terms"), changeFrequency: "yearly", priority: 0.3 },
  ];

  const electionRoutes: MetadataRoute.Sitemap = previewElections.map((election) => ({
    url: absoluteUrl(`/election/${election.slug}`),
    changeFrequency: "daily",
    priority: election.slug.startsWith("president") ? 0.9 : 0.6,
  }));

  return [...staticRoutes, ...electionRoutes];
}
