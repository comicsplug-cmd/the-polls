import type { MetadataRoute } from "next";

/**
 * The operations console is deliberately not part of the public site: it is not
 * linked from any page, it sends X-Robots-Tag, and it is disallowed here. That
 * keeps it out of search results and out of the reader's way.
 */
export default function robots(): MetadataRoute.Robots {
  return {
    rules: [{ userAgent: "*", allow: "/", disallow: ["/admin", "/admin/"] }],
  };
}
