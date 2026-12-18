import type { Candidate, VoteChannel } from "./vote-panel.types";

export const NIGERIAN_STATES: [string, string][] = [
  ["AB", "Abia"], ["AD", "Adamawa"], ["AK", "Akwa Ibom"], ["AN", "Anambra"], ["BA", "Bauchi"], ["BY", "Bayelsa"], ["BE", "Benue"], ["BO", "Borno"], ["CR", "Cross River"], ["DE", "Delta"], ["EB", "Ebonyi"], ["ED", "Edo"], ["EK", "Ekiti"], ["EN", "Enugu"], ["FC", "FCT"], ["GO", "Gombe"], ["IM", "Imo"], ["JI", "Jigawa"], ["KD", "Kaduna"], ["KN", "Kano"], ["KT", "Katsina"], ["KE", "Kebbi"], ["KO", "Kogi"], ["KW", "Kwara"], ["LA", "Lagos"], ["NA", "Nasarawa"], ["NI", "Niger"], ["OG", "Ogun"], ["ON", "Ondo"], ["OS", "Osun"], ["OY", "Oyo"], ["PL", "Plateau"], ["RI", "Rivers"], ["SO", "Sokoto"], ["TA", "Taraba"], ["YO", "Yobe"], ["ZA", "Zamfara"],
];

export function naira(kobo: number): string {
  return new Intl.NumberFormat("en-NG", { style: "currency", currency: "NGN", maximumFractionDigits: 2 }).format(kobo / 100);
}

export function dateInNigeria(value: string): string {
  return new Intl.DateTimeFormat("en-NG", { day: "numeric", month: "long", year: "numeric", timeZone: "Africa/Lagos" }).format(new Date(value));
}

export function deviceToken(): string {
  const key = "the-polls-device-token";
  const generate = () => {
    try {
      return Array.from(crypto.getRandomValues(new Uint8Array(24)), (byte) => byte.toString(16).padStart(2, "0")).join("");
    } catch {
      // Non-secure contexts (plain http on a LAN address) have no Web Crypto.
      return Array.from({ length: 48 }, () => Math.floor(Math.random() * 16).toString(16)).join("");
    }
  };
  try {
    const existing = window.localStorage.getItem(key);
    if (existing) return existing;
    const value = generate();
    window.localStorage.setItem(key, value);
    return value;
  } catch {
    // Private modes can block localStorage. A per-submit token is still a
    // useful soft signal and never blocks checkout.
    return generate();
  }
}

export function filterCandidates(candidates: readonly Candidate[], search: string): Candidate[] {
  const query = search.trim().toLocaleLowerCase();
  if (!query) return [...candidates];
  return candidates.filter((candidate) =>
    `${candidate.name} ${candidate.party} ${candidate.running_mate || ""}`.toLocaleLowerCase().includes(query),
  );
}

/**
 * Why the submit button is unavailable, said next to it rather than only after
 * a failed submit. `null` when the button is actually ready.
 */
export function voteButtonHint(input: {
  busy: boolean;
  isOpen: boolean;
  closed: boolean;
  party: string;
  accepted: boolean;
  candidateCount: number;
}): string | null {
  if (input.busy || (input.isOpen && input.party && input.accepted && input.candidateCount > 0)) return null;
  if (!input.isOpen) return input.closed ? "This poll has closed." : "Voting has not opened yet.";
  if (input.candidateCount === 0) return "The candidate list is not published yet.";
  if (!input.party) return "Select a ticket to continue.";
  return "Accept the terms to continue.";
}

export function submitLabel(input: {
  busy: boolean;
  isOpen: boolean;
  closed: boolean;
  channel: VoteChannel;
  openDate: string;
}): string {
  if (input.busy) return "Opening secure payment…";
  if (input.isOpen) return `Continue to ${input.channel === "card" ? "card payment" : "transfer details"}`;
  return input.closed ? "Poll closed" : `Voting opens ${input.openDate}`;
}

export function buildVoteInitPayload(input: {
  slug: string;
  party: string;
  countryCode: string;
  stateCode: string;
  termsVersion: string;
  channel: VoteChannel;
}) {
  return {
    election: input.slug,
    candidate_party: input.party,
    country_code: input.countryCode || null,
    state_code: input.countryCode === "NG" ? input.stateCode || null : null,
    accepted_terms: true,
    terms_version: input.termsVersion,
    channel: input.channel,
  };
}
