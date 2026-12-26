import { describe, expect, it } from "vitest";
import type { QueryHistoryEntry } from "@/lib/types";
import {
  buildExpensiveQueries,
  buildPartitionHeatmap,
  buildQueryHash,
  filterHistory,
  queryPreview,
} from "./queryInsights";

function entry(overrides: Partial<QueryHistoryEntry> = {}): QueryHistoryEntry {
  return {
    id: Math.random().toString(36).slice(2),
    connectionId: "conn-1",
    database: "orders",
    container: "items",
    query: "SELECT * FROM c",
    queryHash: "qdeadbeef",
    executedAt: new Date().toISOString(),
    success: true,
    useCrossPartition: false,
    partitionKeyValue: "t1",
    requestCharge: 10,
    durationMs: 100,
    resultCount: 5,
    roundTrips: 1,
    outputDocumentCount: 5,
    ...overrides,
  } as QueryHistoryEntry;
}

const daysAgo = (n: number) => new Date(Date.now() - n * 24 * 60 * 60 * 1000).toISOString();
const minutesAgo = (n: number) => new Date(Date.now() - n * 60 * 1000).toISOString();

describe("buildQueryHash", () => {
  it("is stable for the same query", () => {
    expect(buildQueryHash("SELECT * FROM c")).toBe(buildQueryHash("SELECT * FROM c"));
  });

  it("ignores case and whitespace differences", () => {
    expect(buildQueryHash("SELECT  *   FROM c")).toBe(buildQueryHash("select * from c"));
    expect(buildQueryHash("  SELECT * FROM c  ")).toBe(buildQueryHash("SELECT * FROM c"));
    expect(buildQueryHash("SELECT *\nFROM c")).toBe(buildQueryHash("SELECT * FROM c"));
  });

  it("differs for different queries", () => {
    expect(buildQueryHash("SELECT * FROM c")).not.toBe(buildQueryHash("SELECT c.id FROM c"));
  });

  it("always produces a fixed-width prefixed token", () => {
    for (const q of ["", "a", "SELECT * FROM c WHERE c.x = 1"]) {
      expect(buildQueryHash(q)).toMatch(/^q[0-9a-f]{8}$/);
    }
  });
});

describe("queryPreview", () => {
  it("collapses whitespace", () => {
    expect(queryPreview("SELECT  *\n  FROM   c")).toBe("SELECT * FROM c");
  });

  it("returns short queries unchanged", () => {
    expect(queryPreview("SELECT 1")).toBe("SELECT 1");
  });

  it("truncates with an ellipsis at the limit", () => {
    const preview = queryPreview("x".repeat(200), 10);
    expect(preview).toHaveLength(10);
    expect(preview.endsWith("…")).toBe(true);
  });

  it("does not truncate a query exactly at the limit", () => {
    expect(queryPreview("abcde", 5)).toBe("abcde");
  });
});

describe("filterHistory", () => {
  const active = { connectionId: "conn-1", database: "orders", container: "items" };

  it("always excludes other connections", () => {
    const history = [entry(), entry({ connectionId: "conn-2" })];
    expect(filterHistory(history, active, "connection", "all")).toHaveLength(1);
  });

  it("narrows by database and container as scope tightens", () => {
    const history = [
      entry(),
      entry({ database: "billing", container: "invoices" }),
      entry({ container: "other" }),
    ];

    expect(filterHistory(history, active, "connection", "all")).toHaveLength(3);
    expect(filterHistory(history, active, "database", "all")).toHaveLength(2);
    expect(filterHistory(history, active, "container", "all")).toHaveLength(1);
  });

  it("applies the time window", () => {
    const history = [entry({ executedAt: daysAgo(0) }), entry({ executedAt: daysAgo(10) })];

    expect(filterHistory(history, active, "container", "24h")).toHaveLength(1);
    expect(filterHistory(history, active, "container", "7d")).toHaveLength(1);
    expect(filterHistory(history, active, "container", "30d")).toHaveLength(2);
    expect(filterHistory(history, active, "container", "all")).toHaveLength(2);
  });

  it("drops entries with an unparseable timestamp when a window is active", () => {
    const history = [entry({ executedAt: "not-a-date" })];
    expect(filterHistory(history, active, "container", "24h")).toHaveLength(0);
    // With no window there is nothing to compare against, so it is kept.
    expect(filterHistory(history, active, "container", "all")).toHaveLength(1);
  });
});

describe("buildPartitionHeatmap", () => {
  it("excludes failed runs", () => {
    expect(buildPartitionHeatmap([entry({ success: false })])).toEqual([]);
  });

  it("groups by partition key and averages per run", () => {
    const [bucket] = buildPartitionHeatmap([
      entry({ partitionKeyValue: "t1", requestCharge: 10, durationMs: 100, roundTrips: 1 }),
      entry({ partitionKeyValue: "t1", requestCharge: 20, durationMs: 300, roundTrips: 3 }),
    ]);

    expect(bucket).toMatchObject({
      partitionKey: "t1",
      runs: 2,
      totalRu: 30,
      avgRu: 15,
      avgDurationMs: 200,
      avgRoundTrips: 2,
    });
  });

  it("pools all cross-partition runs into one labelled bucket", () => {
    const buckets = buildPartitionHeatmap([
      entry({ useCrossPartition: true, partitionKeyValue: "t1" }),
      entry({ useCrossPartition: true, partitionKeyValue: "t2" }),
    ]);

    expect(buckets).toHaveLength(1);
    expect(buckets[0]).toMatchObject({
      partitionKey: "Cross-partition fan-out",
      crossPartition: true,
      runs: 2,
    });
  });

  it("labels a blank partition key distinctly", () => {
    const [bucket] = buildPartitionHeatmap([entry({ partitionKeyValue: "  " })]);
    expect(bucket.partitionKey).toBe("(empty)");
  });

  it("sorts buckets by total RU, descending", () => {
    const buckets = buildPartitionHeatmap([
      entry({ partitionKeyValue: "cheap", requestCharge: 1 }),
      entry({ partitionKeyValue: "pricey", requestCharge: 100 }),
    ]);

    expect(buckets.map((b) => b.partitionKey)).toEqual(["pricey", "cheap"]);
  });

  it("falls back to resultCount when outputDocumentCount is absent", () => {
    const [bucket] = buildPartitionHeatmap([
      entry({ outputDocumentCount: undefined, resultCount: 7 }),
    ]);
    expect(bucket.totalOutputDocs).toBe(7);
  });
});

describe("buildExpensiveQueries", () => {
  it("groups runs by query hash", () => {
    const rows = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 10 }),
      entry({ queryHash: "qa", requestCharge: 20 }),
      entry({ queryHash: "qb", requestCharge: 5 }),
    ]);

    expect(rows).toHaveLength(2);
    expect(rows[0]).toMatchObject({ queryHash: "qa", runs: 2, totalRu: 30, avgRu: 15 });
  });

  it("counts failures but excludes them from cost averages", () => {
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 10, durationMs: 100 }),
      entry({ queryHash: "qa", success: false, requestCharge: undefined, durationMs: undefined }),
    ]);

    expect(row).toMatchObject({ runs: 2, failures: 1, totalRu: 10, avgRu: 10, avgLatencyMs: 100 });
  });

  it("computes the fan-out rate across all runs", () => {
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", useCrossPartition: true }),
      entry({ queryHash: "qa", useCrossPartition: false }),
      entry({ queryHash: "qa", useCrossPartition: false }),
    ]);

    expect(row.fanoutRate).toBeCloseTo(1 / 3);
  });

  it("reports p95 latency from successful runs", () => {
    const entries = Array.from({ length: 20 }, (_, i) =>
      entry({ queryHash: "qa", durationMs: (i + 1) * 10 }),
    );
    const [row] = buildExpensiveQueries(entries);
    expect(row.p95LatencyMs).toBe(190);
  });

  it("returns zeroed metrics when no run produced samples", () => {
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", success: false, requestCharge: undefined, durationMs: undefined }),
    ]);

    expect(row).toMatchObject({ avgRu: 0, avgLatencyMs: 0, avgRoundTrips: 0, p95LatencyMs: 0 });
  });

  it("sorts by total RU and honours topN", () => {
    const rows = buildExpensiveQueries(
      [
        entry({ queryHash: "qa", requestCharge: 1 }),
        entry({ queryHash: "qb", requestCharge: 50 }),
        entry({ queryHash: "qc", requestCharge: 10 }),
      ],
      2,
    );

    expect(rows.map((r) => r.queryHash)).toEqual(["qb", "qc"]);
  });

  it("derives a hash when the entry lacks one", () => {
    const rows = buildExpensiveQueries([
      entry({ queryHash: undefined, query: "SELECT * FROM c" }),
      entry({ queryHash: undefined, query: "select  *  from  c" }),
    ]);

    // Both normalize to the same query, so they group together.
    expect(rows).toHaveLength(1);
    expect(rows[0].runs).toBe(2);
  });

  it("reports no drift until a query has run twice", () => {
    const [row] = buildExpensiveQueries([entry({ queryHash: "qa", requestCharge: 10 })]);

    expect(row).toMatchObject({
      baselineRu: null,
      recentRu: null,
      ruDelta: null,
      ruDriftRate: null,
      isRegression: false,
    });
  });

  it("compares the newer half of the runs against the older half", () => {
    // Newest-first, the order the store hands history over in.
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 30, executedAt: minutesAgo(1) }),
      entry({ queryHash: "qa", requestCharge: 30, executedAt: minutesAgo(2) }),
      entry({ queryHash: "qa", requestCharge: 10, executedAt: minutesAgo(3) }),
      entry({ queryHash: "qa", requestCharge: 10, executedAt: minutesAgo(4) }),
    ]);

    expect(row.baselineRu).toBe(10);
    expect(row.recentRu).toBe(30);
    expect(row.ruDelta).toBe(20);
    expect(row.ruDriftRate).toBeCloseTo(2);
    expect(row.isRegression).toBe(true);
  });

  it("reports an improvement as negative drift, not a regression", () => {
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 5, executedAt: minutesAgo(1) }),
      entry({ queryHash: "qa", requestCharge: 50, executedAt: minutesAgo(2) }),
    ]);

    expect(row.ruDelta).toBe(-45);
    expect(row.isRegression).toBe(false);
  });

  it("ignores drift that is large in percent but tiny in RU", () => {
    // 0.2 RU to 0.4 RU doubles, and matters to nobody.
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 0.4, executedAt: minutesAgo(1) }),
      entry({ queryHash: "qa", requestCharge: 0.2, executedAt: minutesAgo(2) }),
    ]);

    expect(row.ruDriftRate).toBeCloseTo(1);
    expect(row.isRegression).toBe(false);
  });

  it("ignores a large absolute move that is a small share of the baseline", () => {
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 205, executedAt: minutesAgo(1) }),
      entry({ queryHash: "qa", requestCharge: 200, executedAt: minutesAgo(2) }),
    ]);

    expect(row.ruDelta).toBe(5);
    expect(row.ruDriftRate).toBeCloseTo(0.025);
    expect(row.isRegression).toBe(false);
  });

  it("leaves the drift rate undefined when the baseline cost was zero", () => {
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 40, executedAt: minutesAgo(1) }),
      entry({ queryHash: "qa", requestCharge: 0, executedAt: minutesAgo(2) }),
    ]);

    expect(row.ruDelta).toBe(40);
    expect(row.ruDriftRate).toBeNull();
    // Without a baseline to divide by there is nothing to call a regression.
    expect(row.isRegression).toBe(false);
  });

  it("excludes failed runs from the comparison", () => {
    const [row] = buildExpensiveQueries([
      entry({ queryHash: "qa", requestCharge: 30, executedAt: minutesAgo(1) }),
      entry({
        queryHash: "qa",
        success: false,
        requestCharge: undefined,
        executedAt: minutesAgo(2),
      }),
      entry({ queryHash: "qa", requestCharge: 10, executedAt: minutesAgo(3) }),
    ]);

    expect(row.baselineRu).toBe(10);
    expect(row.recentRu).toBe(30);
  });

  it("returns an empty list for empty input", () => {
    expect(buildExpensiveQueries([])).toEqual([]);
    expect(buildPartitionHeatmap([])).toEqual([]);
  });
});
