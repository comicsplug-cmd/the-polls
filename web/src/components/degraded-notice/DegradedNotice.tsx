import type { FeedStatus } from "@/shared/api";
import "./degraded-notice.styles.css";

/**
 * Shown when the page is rendering bundled sample data because the API failed.
 *
 * This exists because the fallback is otherwise invisible: the site looked
 * healthy for three hours while the API was down, showing "0 counted ballots"
 * that a reader would reasonably take as "no votes yet".
 */
export function DegradedNotice({ status }: { status: FeedStatus }) {
  if (status === "live") return null;
  return (
    <div className="degraded-banner wrap" role="alert">
      <strong>NOT LIVE DATA</strong>{" "}
      {status === "error"
        ? "The count service returned an error. The figures below are sample data, not live results."
        : "The count service is unreachable. The figures below are sample data, not live results."}
    </div>
  );
}
