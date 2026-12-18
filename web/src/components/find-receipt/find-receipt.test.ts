import { describe, expect, it } from "vitest";
import { normaliseReceiptId } from "./find-receipt.logic";

const VALID_RECEIPT = "pr_0123456789abcdef0123456789abcdef";
const VALID_CODE = "TP26-1A2B3C4D-5E6F7A8B";

describe("normaliseReceiptId", () => {
  describe("receipt IDs", () => {
    it("accepts a well-formed receipt ID", () => {
      expect(normaliseReceiptId(VALID_RECEIPT)).toBe(VALID_RECEIPT);
    });

    it("folds upper-case hex down to lower case", () => {
      expect(normaliseReceiptId("PR_0123456789ABCDEF0123456789ABCDEF")).toBe(
        "pr_0123456789abcdef0123456789abcdef",
      );
    });

    it("trims surrounding whitespace before validating", () => {
      expect(normaliseReceiptId(`  ${VALID_RECEIPT}\n`)).toBe(VALID_RECEIPT);
    });

    it("rejects a receipt ID with too few characters", () => {
      expect(normaliseReceiptId("pr_0123456789abcdef")).toBeNull();
    });

    it("rejects a receipt ID with non-hex characters", () => {
      expect(normaliseReceiptId(`pr_${"z".repeat(32)}`)).toBeNull();
    });

    it("rejects the prefix on its own", () => {
      expect(normaliseReceiptId("pr_")).toBeNull();
    });
  });

  describe("ballot codes", () => {
    it("accepts a well-formed ballot code", () => {
      expect(normaliseReceiptId(VALID_CODE)).toBe(VALID_CODE);
    });

    it("folds lower-case codes up to upper case", () => {
      expect(normaliseReceiptId("tp26-1a2b3c4d-5e6f7a8b")).toBe(VALID_CODE);
    });

    it("accepts a mixed-case code", () => {
      expect(normaliseReceiptId("Tp26-1a2B3c4d-5e6F7a8b")).toBe(VALID_CODE);
    });

    it("rejects a code whose groups are the wrong length", () => {
      expect(normaliseReceiptId("TP26-1A2B3C4-5E6F7A8B")).toBeNull();
      expect(normaliseReceiptId("TP26-1A2B3C4D5-5E6F7A8B")).toBeNull();
    });

    it("accepts a code minted in the next cycle", () => {
      expect(normaliseReceiptId("TP27-1A2B3C4D-5E6F7A8B")).toBe("TP27-1A2B3C4D-5E6F7A8B");
    });

    it("rejects a code with a non-numeric year prefix", () => {
      expect(normaliseReceiptId("TPXX-1A2B3C4D-5E6F7A8B")).toBeNull();
    });

    it("rejects a code missing the separator", () => {
      expect(normaliseReceiptId("TP26-1A2B3C4D5E6F7A8B")).toBeNull();
    });
  });

  describe("anything else", () => {
    it("rejects an empty string", () => {
      expect(normaliseReceiptId("")).toBeNull();
    });

    it("rejects whitespace only", () => {
      expect(normaliseReceiptId("   ")).toBeNull();
    });

    it("rejects free text", () => {
      expect(normaliseReceiptId("my receipt")).toBeNull();
    });

    it("rejects a partial match embedded in a longer string", () => {
      expect(normaliseReceiptId(`${VALID_RECEIPT} extra`)).toBeNull();
    });
  });
});
