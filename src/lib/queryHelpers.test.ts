import { describe, expect, it } from "vitest";
import {
  countAllQuery,
  countByFieldQuery,
  distinctValuesQuery,
  escapeSqlString,
  estimateRu,
  fieldPathToAccessor,
  fieldStatsQuery,
  historyFavoriteKey,
  isSafeFieldPath,
  missingFieldQuery,
  pkPathToField,
  recentCountQuery,
  recentDocumentsQuery,
  savedFavoriteKey,
} from "./queryHelpers";

describe("escapeSqlString", () => {
  it("leaves ordinary values untouched", () => {
    expect(escapeSqlString("tenant-1")).toBe("tenant-1");
  });

  it("doubles single quotes so the literal cannot be broken out of", () => {
    expect(escapeSqlString("o'brien")).toBe("o''brien");
    expect(escapeSqlString("'; DROP")).toBe("''; DROP");
    expect(escapeSqlString("a'b'c")).toBe("a''b''c");
  });

  it("handles an empty value", () => {
    expect(escapeSqlString("")).toBe("");
  });
});

describe("pkPathToField", () => {
  it("converts a simple path", () => {
    expect(pkPathToField("/tenantId")).toBe("c.tenantId");
  });

  it("converts a hierarchical path to dotted access", () => {
    expect(pkPathToField("/address/city")).toBe("c.address.city");
  });

  it("falls back to c.id for empty paths", () => {
    expect(pkPathToField("")).toBe("c.id");
    expect(pkPathToField("/")).toBe("c.id");
  });

  it("tolerates a missing leading slash", () => {
    expect(pkPathToField("tenantId")).toBe("c.tenantId");
  });
});

describe("estimateRu", () => {
  it("returns a band with high above low", () => {
    const { low, high } = estimateRu("SELECT * FROM c", false, 100);
    expect(low).toBeGreaterThanOrEqual(1);
    expect(high).toBeGreaterThan(low);
  });

  it("rates cross-partition higher than single-partition", () => {
    const single = estimateRu("SELECT c.id FROM c WHERE c.a = 1", false, 100);
    const cross = estimateRu("SELECT c.id FROM c WHERE c.a = 1", true, 100);
    expect(cross.low).toBeGreaterThan(single.low);
  });

  it("rates a filtered query cheaper than an unfiltered one", () => {
    const filtered = estimateRu("SELECT c.id FROM c WHERE c.a = 1", false, 100);
    const unfiltered = estimateRu("SELECT c.id FROM c", false, 100);
    expect(unfiltered.low).toBeGreaterThan(filtered.low);
  });

  it("penalizes SELECT *, ORDER BY, GROUP BY and JOIN", () => {
    const baseline = estimateRu("SELECT c.id FROM c WHERE c.a = 1", false, 100).low;

    expect(estimateRu("SELECT * FROM c WHERE c.a = 1", false, 100).low).toBeGreaterThan(baseline);
    expect(
      estimateRu("SELECT c.id FROM c WHERE c.a = 1 ORDER BY c.b", false, 100).low,
    ).toBeGreaterThan(baseline);
    expect(
      estimateRu("SELECT c.id FROM c WHERE c.a = 1 GROUP BY c.b", false, 100).low,
    ).toBeGreaterThan(baseline);
    expect(
      estimateRu("SELECT c.id FROM c JOIN d IN c.items WHERE c.a = 1", false, 100).low,
    ).toBeGreaterThan(baseline);
  });

  it("is case-insensitive about SQL keywords", () => {
    expect(estimateRu("select * from c where c.a = 1", false, 100)).toEqual(
      estimateRu("SELECT * FROM C WHERE C.A = 1", false, 100),
    );
  });

  it("scales with maxItems but clamps the factor at both ends", () => {
    const small = estimateRu("SELECT * FROM c", false, 1);
    const medium = estimateRu("SELECT * FROM c", false, 320);
    const huge = estimateRu("SELECT * FROM c", false, 100_000);

    expect(medium.low).toBeGreaterThan(small.low);
    // Above the clamp the estimate stops growing.
    expect(huge.low).toBe(medium.low);
  });

  it("never returns a low below 1", () => {
    expect(estimateRu("SELECT c.id FROM c WHERE c.a = 1", false, 1).low).toBeGreaterThanOrEqual(1);
  });
});

describe("favorite keys", () => {
  it("namespaces saved and history keys separately", () => {
    expect(savedFavoriteKey("q1")).toBe("saved:q1");
    expect(historyFavoriteKey("c", "d", "k", "SELECT 1")).toMatch(/^history:/);
  });

  it("normalizes history query text so reruns share one key", () => {
    const a = historyFavoriteKey("c", "d", "k", "  SELECT * FROM c  ");
    const b = historyFavoriteKey("c", "d", "k", "select * from c");
    expect(a).toBe(b);
  });

  it("keeps different containers distinct", () => {
    expect(historyFavoriteKey("c", "d", "k1", "q")).not.toBe(
      historyFavoriteKey("c", "d", "k2", "q"),
    );
  });
});

describe("field path safety", () => {
  it("accepts plain and dotted identifiers, with or without a leading slash", () => {
    expect(fieldPathToAccessor("status")).toBe("c.status");
    expect(fieldPathToAccessor("address.city")).toBe("c.address.city");
    expect(fieldPathToAccessor("/tenantId")).toBe("c.tenantId");
    expect(fieldPathToAccessor("  status  ")).toBe("c.status");
    expect(fieldPathToAccessor("tags[0]")).toBe("c.tags[0]");
  });

  it("rejects anything that could end the expression", () => {
    // Cosmos DB has no bind parameters for identifiers, so these are spliced in
    // verbatim — a rejected path is the only thing standing between a typo and
    // an injected clause.
    for (const path of [
      "",
      "   ",
      "status'",
      "status; DROP",
      "a b",
      "1status",
      "status--",
      "a..b",
      "c.*",
    ]) {
      expect(isSafeFieldPath(path), path).toBe(false);
      expect(fieldPathToAccessor(path), path).toBeNull();
    }
  });
});

describe("count and stat queries", () => {
  it("counts every document", () => {
    expect(countAllQuery()).toBe("SELECT VALUE COUNT(1) FROM c");
  });

  it("counts by field with COUNT(1) so missing fields still group", () => {
    expect(countByFieldQuery("c.status")).toBe(
      "SELECT c.status AS value, COUNT(1) AS count FROM c GROUP BY c.status",
    );
  });

  it("lists distinct values", () => {
    expect(distinctValuesQuery("c.status")).toBe("SELECT DISTINCT VALUE c.status FROM c");
  });

  it("aggregates a numeric field into one row", () => {
    expect(fieldStatsQuery("c.total")).toBe(
      'SELECT VALUE { "count": COUNT(1), "min": MIN(c.total), "max": MAX(c.total), ' +
        '"avg": AVG(c.total), "sum": SUM(c.total) } FROM c',
    );
  });

  it("finds documents missing a field", () => {
    expect(missingFieldQuery("c.email")).toBe("SELECT * FROM c WHERE NOT IS_DEFINED(c.email)");
  });
});

describe("recent activity queries", () => {
  // 2026-07-22T00:00:00Z, so the cutoffs are checkable by hand.
  const now = 1_784_678_400_000;
  const nowSeconds = now / 1000;

  it("resolves the window to an epoch second literal", () => {
    expect(recentDocumentsQuery(7, now)).toBe(
      `SELECT * FROM c WHERE c._ts >= ${nowSeconds - 7 * 86400} ORDER BY c._ts DESC`,
    );
    expect(recentCountQuery(1, now)).toBe(
      `SELECT VALUE COUNT(1) FROM c WHERE c._ts >= ${nowSeconds - 86400}`,
    );
  });

  it("truncates a fractional day count rather than emitting a fractional cutoff", () => {
    expect(recentDocumentsQuery(2.9, now)).toContain(`${nowSeconds - 2 * 86400}`);
  });

  it("defaults to the current time", () => {
    // Only the shape matters here; the cutoff moves with the clock.
    expect(recentCountQuery(1)).toMatch(/^SELECT VALUE COUNT\(1\) FROM c WHERE c\._ts >= \d+$/);
  });
});
