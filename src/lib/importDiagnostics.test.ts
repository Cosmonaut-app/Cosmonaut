import { describe, expect, it } from "vitest";
import { buildFailureExplanations } from "./importDiagnostics";

describe("buildFailureExplanations", () => {
  it("returns nothing when the import had no errors", () => {
    expect(buildFailureExplanations([])).toEqual([]);
  });

  it("identifies conflicts", () => {
    expect(buildFailureExplanations(["Document d1: 409 Conflict"])[0]).toMatch(/already exist/);
    expect(buildFailureExplanations(["resource already exists"])[0]).toMatch(/already exist/);
  });

  it("identifies partition-key problems", () => {
    expect(buildFailureExplanations(["Invalid partition key supplied"])[0]).toMatch(
      /partition-key values/,
    );
  });

  it("identifies oversized documents", () => {
    expect(buildFailureExplanations(["413 payload too large"])[0]).toMatch(/item size limits/);
  });

  it("identifies throttling", () => {
    expect(buildFailureExplanations(["429 TooManyRequests"])[0]).toMatch(/throttled/);
  });

  it("identifies authorization failures", () => {
    expect(buildFailureExplanations(["401 Unauthorized"])[0]).toMatch(/Authorization/);
    expect(buildFailureExplanations(["403 Forbidden"])[0]).toMatch(/Authorization/);
  });

  it("matches case-insensitively", () => {
    expect(buildFailureExplanations(["CONFLICT: ALREADY EXISTS"])).toHaveLength(1);
  });

  it("collapses many identical errors into one explanation", () => {
    const errors = Array.from({ length: 500 }, (_, i) => `Document d${i}: 409 Conflict`);
    expect(buildFailureExplanations(errors)).toHaveLength(1);
  });

  it("does not mistake digits inside a document id for a status code", () => {
    // Regression: "d413" once triggered the item-size explanation, and "d429"
    // the throttling one, purely from substring matching.
    const reasons = buildFailureExplanations(["Document d413-429-403: 409 Conflict"]);
    expect(reasons).toHaveLength(1);
    expect(reasons[0]).toMatch(/already exist/);
  });

  it("still matches a status code adjacent to punctuation", () => {
    expect(buildFailureExplanations(["Document x: (429) throttled"])[0]).toMatch(/throttled/);
    expect(buildFailureExplanations(["status=413"])[0]).toMatch(/item size limits/);
  });

  it("reports every distinct failure class present", () => {
    const reasons = buildFailureExplanations(["409 Conflict", "429 throttled", "403 Forbidden"]);

    expect(reasons).toHaveLength(3);
    expect(reasons[0]).toMatch(/already exist/);
    expect(reasons[1]).toMatch(/throttled/);
    expect(reasons[2]).toMatch(/Authorization/);
  });

  it("falls back to pointing at the raw list for unrecognized errors", () => {
    const reasons = buildFailureExplanations(["something entirely unexpected"]);
    expect(reasons).toHaveLength(1);
    expect(reasons[0]).toMatch(/error list below/);
  });
});
