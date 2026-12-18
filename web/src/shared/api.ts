import { previewElections, previewTally } from "@/shared/preview-data";

export const serverApi = process.env.API_SERVER_BASE || "http://127.0.0.1:8080/api";

/**
 * How long a single API call may take before it is treated as unreachable.
 * Without this, a hung API hangs the server-side render with no upper bound.
 */
const TIMEOUT_MS = 5000;

export type FeedStatus = "live" | "unreachable" | "error";

/**
 * A value plus where it came from. Callers must be able to tell live data from
 * the bundled fallback, because the two render identically otherwise — which is
 * how a three-hour API outage looked like a working poll with no votes yet.
 */
export type Feed<T> = { data: T; status: FeedStatus };

type Attempt<T> = { ok: true; data: T } | { ok: false; status: Exclude<FeedStatus, "live"> };

export type PublicConfig = {
  terms_version: string;
  base_amount_kobo: number;
  base_amount_ngn: number;
  demo_mode: boolean;
  open_polls_now: boolean;
  mode: "test" | "live";
  payments_ready: boolean;
  server_now: string;
};

export const PREVIEW_TERMS_VERSION = "2026-11-25-draft";

async function attempt<T>(path: string): Promise<Attempt<T>> {
  try {
    const response = await fetch(`${serverApi}${path}`, {
      cache: "no-store",
      signal: AbortSignal.timeout(TIMEOUT_MS),
    });
    // A non-2xx is a real server fault, not "the API is missing": report it as
    // an error so the page can say so instead of quietly showing sample data.
    if (!response.ok) return { ok: false, status: "error" };
    return { ok: true, data: (await response.json()) as T };
  } catch {
    return { ok: false, status: "unreachable" };
  }
}

export async function getConfig(): Promise<Feed<PublicConfig>> {
  const result = await attempt<PublicConfig>("/config");
  if (result.ok) return { data: result.data, status: "live" };
  return {
    data: {
      terms_version: PREVIEW_TERMS_VERSION,
      base_amount_kobo: 10_000,
      base_amount_ngn: 100,
      demo_mode: false,
      open_polls_now: false,
      mode: "test",
      payments_ready: false,
      server_now: new Date().toISOString(),
    },
    status: result.status,
  };
}

export async function getElection<T = unknown>(slug: string): Promise<Feed<T | null>> {
  const result = await attempt<T>(`/elections/${encodeURIComponent(slug)}`);
  if (result.ok) return { data: result.data, status: "live" };
  const fallback = previewElections.find((election) => election.slug === slug) || null;
  return { data: fallback as T | null, status: result.status };
}

export async function getElections<T = unknown>(): Promise<Feed<T[]>> {
  const result = await attempt<T[]>("/elections");
  if (result.ok) return { data: result.data, status: "live" };
  return { data: previewElections as T[], status: result.status };
}

export async function getTally<T = unknown>(slug: string): Promise<Feed<T | null>> {
  const result = await attempt<T>(`/elections/${encodeURIComponent(slug)}/tally`);
  if (result.ok) return { data: result.data, status: "live" };
  return { data: previewTally(slug) as T | null, status: result.status };
}

/**
 * Every poll's tally in one request, keyed by slug.
 *
 * The home page used to call `/tally` once per poll — 29 round trips per render
 * — and then mount 29 independent client timers. One call and one timer keep a
 * single open tab from being the busiest client of the API.
 */
export async function getTallies<T = unknown>(): Promise<Feed<Record<string, T>>> {
  const result = await attempt<{ tallies: Record<string, T> }>("/tallies");
  if (result.ok) return { data: result.data.tallies ?? {}, status: "live" };
  const fallback: Record<string, T> = {};
  for (const election of previewElections) {
    const tally = previewTally(election.slug);
    if (tally) fallback[election.slug] = tally as T;
  }
  return { data: fallback, status: result.status };
}
