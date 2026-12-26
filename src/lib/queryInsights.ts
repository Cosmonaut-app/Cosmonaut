import type { QueryHistoryEntry } from "@/lib/types";

export type InsightsScope = "container" | "database" | "connection";
export type InsightsWindow = "24h" | "7d" | "30d" | "all";

export type PartitionHeatmapBucket = {
  partitionKey: string;
  runs: number;
  totalRu: number;
  avgRu: number;
  avgDurationMs: number;
  avgRoundTrips: number;
  totalOutputDocs: number;
  crossPartition: boolean;
};

export type ExpensiveQueryRow = {
  queryHash: string;
  queryPreview: string;
  runs: number;
  failures: number;
  totalRu: number;
  avgRu: number;
  p95LatencyMs: number;
  avgLatencyMs: number;
  avgRoundTrips: number;
  fanoutRate: number;
  /** Mean RU of the older half of this query's runs, or null with fewer than two. */
  baselineRu: number | null;
  /** Mean RU of the newer half. */
  recentRu: number | null;
  /** `recentRu - baselineRu`: positive means the query got more expensive. */
  ruDelta: number | null;
  /** `ruDelta` as a fraction of the baseline. Null when the baseline is zero. */
  ruDriftRate: number | null;
  /** Drift large enough, in both relative and absolute terms, to be worth a look. */
  isRegression: boolean;
};

/**
 * How much worse a query has to get before the dashboard calls it a regression.
 *
 * Both thresholds have to be crossed. The relative one alone flags a query that
 * went from 0.3 RU to 0.5; the absolute one alone flags a genuinely expensive
 * query that wobbled by a few percent. Neither is worth interrupting someone
 * over.
 */
export const RU_REGRESSION_RATE = 0.25;
export const RU_REGRESSION_ABSOLUTE = 1;

function mean(values: number[]): number {
  if (values.length === 0) return 0;
  return values.reduce((acc, value) => acc + value, 0) / values.length;
}

/**
 * Splits a query's RU samples into an older and a newer half and compares them.
 *
 * Comparing the single latest run against a lifetime average makes every noisy
 * query look like a regression; comparing halves smooths that out while still
 * reacting inside a handful of runs — which is the point, since this is meant
 * to be seen before the change reaches production.
 *
 * `samples` must be in chronological order.
 */
function ruDrift(samples: number[]) {
  if (samples.length < 2) {
    return {
      baselineRu: null,
      recentRu: null,
      ruDelta: null,
      ruDriftRate: null,
      isRegression: false,
    };
  }

  const split = Math.floor(samples.length / 2);
  const baselineRu = mean(samples.slice(0, split));
  const recentRu = mean(samples.slice(split));
  const ruDelta = recentRu - baselineRu;
  const ruDriftRate = baselineRu > 0 ? ruDelta / baselineRu : null;

  return {
    baselineRu,
    recentRu,
    ruDelta,
    ruDriftRate,
    isRegression:
      ruDelta >= RU_REGRESSION_ABSOLUTE &&
      ruDriftRate !== null &&
      ruDriftRate >= RU_REGRESSION_RATE,
  };
}

function normalizeWhitespace(value: string): string {
  return value.replace(/\s+/g, " ").trim();
}

export function buildQueryHash(query: string): string {
  const normalized = normalizeWhitespace(query).toLowerCase();
  let hash = 2166136261;
  for (let i = 0; i < normalized.length; i += 1) {
    hash ^= normalized.charCodeAt(i);
    hash = Math.imul(hash, 16777619);
  }
  return `q${(hash >>> 0).toString(16).padStart(8, "0")}`;
}

export function queryPreview(query: string, max = 80): string {
  const compact = normalizeWhitespace(query);
  if (compact.length <= max) return compact;
  return `${compact.slice(0, max - 1)}…`;
}

function percentile95(values: number[]): number {
  if (values.length === 0) return 0;
  const sorted = [...values].sort((a, b) => a - b);
  const idx = Math.min(sorted.length - 1, Math.ceil(sorted.length * 0.95) - 1);
  return sorted[idx];
}

function windowStart(window: InsightsWindow): number | null {
  const now = Date.now();
  if (window === "24h") return now - 24 * 60 * 60 * 1000;
  if (window === "7d") return now - 7 * 24 * 60 * 60 * 1000;
  if (window === "30d") return now - 30 * 24 * 60 * 60 * 1000;
  return null;
}

export function filterHistory(
  history: QueryHistoryEntry[],
  active: { connectionId: string; database: string; container: string },
  scope: InsightsScope,
  window: InsightsWindow,
): QueryHistoryEntry[] {
  const start = windowStart(window);
  return history.filter((entry) => {
    if (entry.connectionId !== active.connectionId) return false;
    if (scope === "database" && entry.database !== active.database) return false;
    if (scope === "container" && entry.container !== active.container) return false;
    if (!start) return true;
    const ts = Date.parse(entry.executedAt);
    return Number.isFinite(ts) && ts >= start;
  });
}

export function buildPartitionHeatmap(entries: QueryHistoryEntry[]): PartitionHeatmapBucket[] {
  const successful = entries.filter((entry) => entry.success);
  const buckets = new Map<string, PartitionHeatmapBucket>();

  for (const entry of successful) {
    const crossPartition = !!entry.useCrossPartition;
    const key = crossPartition
      ? "__cross_partition__"
      : entry.partitionKeyValue?.trim()
        ? entry.partitionKeyValue.trim()
        : "(empty)";
    const label = crossPartition ? "Cross-partition fan-out" : key;
    const bucket = buckets.get(key) ?? {
      partitionKey: label,
      runs: 0,
      totalRu: 0,
      avgRu: 0,
      avgDurationMs: 0,
      avgRoundTrips: 0,
      totalOutputDocs: 0,
      crossPartition,
    };

    bucket.runs += 1;
    bucket.totalRu += entry.requestCharge ?? 0;
    bucket.avgDurationMs += entry.durationMs ?? 0;
    bucket.avgRoundTrips += entry.roundTrips ?? 0;
    bucket.totalOutputDocs += entry.outputDocumentCount ?? entry.resultCount ?? 0;
    buckets.set(key, bucket);
  }

  return [...buckets.values()]
    .map((bucket) => ({
      ...bucket,
      avgRu: bucket.runs > 0 ? bucket.totalRu / bucket.runs : 0,
      avgDurationMs: bucket.runs > 0 ? bucket.avgDurationMs / bucket.runs : 0,
      avgRoundTrips: bucket.runs > 0 ? bucket.avgRoundTrips / bucket.runs : 0,
    }))
    .sort((a, b) => b.totalRu - a.totalRu);
}

export function buildExpensiveQueries(
  entries: QueryHistoryEntry[],
  topN = 10,
): ExpensiveQueryRow[] {
  const groups = new Map<
    string,
    {
      queryHash: string;
      queryPreview: string;
      runs: number;
      failures: number;
      totalRu: number;
      ruSamples: Array<{ at: number; ru: number }>;
      latencySamples: number[];
      roundTripSamples: number[];
      fanoutRuns: number;
    }
  >();

  for (const entry of entries) {
    const hash = entry.queryHash ?? buildQueryHash(entry.query);
    const group = groups.get(hash) ?? {
      queryHash: hash,
      queryPreview: queryPreview(entry.query),
      runs: 0,
      failures: 0,
      totalRu: 0,
      ruSamples: [],
      latencySamples: [],
      roundTripSamples: [],
      fanoutRuns: 0,
    };

    group.runs += 1;
    if (!entry.success) group.failures += 1;
    if (entry.success && typeof entry.requestCharge === "number") {
      const at = Date.parse(entry.executedAt);
      group.totalRu += entry.requestCharge;
      group.ruSamples.push({ at: Number.isFinite(at) ? at : 0, ru: entry.requestCharge });
    }
    if (entry.success && typeof entry.durationMs === "number") {
      group.latencySamples.push(entry.durationMs);
    }
    if (entry.success && typeof entry.roundTrips === "number") {
      group.roundTripSamples.push(entry.roundTrips);
    }
    if (entry.useCrossPartition) group.fanoutRuns += 1;

    groups.set(hash, group);
  }

  return [...groups.values()]
    .map((group) => {
      // History reaches here newest-first, and drift is only meaningful in the
      // order the runs happened. The sort is stable, so samples whose timestamp
      // did not parse keep their relative order instead of being scattered.
      const ruSamples = [...group.ruSamples].sort((a, b) => a.at - b.at).map((s) => s.ru);
      const avgRu = mean(ruSamples);
      const avgLatencyMs = mean(group.latencySamples);
      const avgRoundTrips = mean(group.roundTripSamples);
      return {
        queryHash: group.queryHash,
        queryPreview: group.queryPreview,
        runs: group.runs,
        failures: group.failures,
        totalRu: group.totalRu,
        avgRu,
        p95LatencyMs: percentile95(group.latencySamples),
        avgLatencyMs,
        avgRoundTrips,
        fanoutRate: group.runs > 0 ? group.fanoutRuns / group.runs : 0,
        ...ruDrift(ruSamples),
      };
    })
    .sort((a, b) => b.totalRu - a.totalRu)
    .slice(0, topN);
}
