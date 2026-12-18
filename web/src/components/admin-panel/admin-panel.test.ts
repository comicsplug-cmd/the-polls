import { describe, expect, it } from "vitest";
import { SETTING_GROUPS, formatKobo } from "./admin-panel.logic";

describe("SETTING_GROUPS", () => {
  it("lists every server toggle exactly once", () => {
    const keys = SETTING_GROUPS.flatMap((group) => group.items.map((item) => item.key));
    expect(keys.sort()).toEqual(
      [
        "paid_polling_enabled",
        "demo_mode",
        "open_polls_now",
        "fee_pass_through_confirmed",
        "terms_approved",
        "legal_review_approved",
        "paystack_live_approved",
        "roster_verification_approved",
        "payment_refund_rehearsals_complete",
        "production_domain_configured",
        "backups_and_restore_verified",
        "refund_reserve_ready",
        "admin_controls_verified",
      ].sort(),
    );
  });

  it("gives every setting a label and help text", () => {
    for (const group of SETTING_GROUPS) {
      expect(group.title).not.toBe("");
      expect(group.blurb).not.toBe("");
      for (const item of group.items) {
        expect(item.label).not.toBe("");
        expect(item.help).not.toBe("");
      }
    }
  });
});

describe("formatKobo", () => {
  it("formats kobo as naira with two decimals", () => {
    expect(formatKobo(10_000)).toBe("₦100.00");
    expect(formatKobo(10_153)).toBe("₦101.53");
    expect(formatKobo(0)).toBe("₦0.00");
  });
});
