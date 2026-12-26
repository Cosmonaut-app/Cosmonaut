import { Download } from "lucide-react";
import { useMemo, useState } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import {
  buildExpensiveQueries,
  buildPartitionHeatmap,
  type ExpensiveQueryRow,
  filterHistory,
  type InsightsScope,
  type InsightsWindow,
  type PartitionHeatmapBucket,
} from "@/lib/queryInsights";
import { useQueryStore } from "@/stores/queryStore";

function barWidth(value: number, max: number): string {
  if (max <= 0) return "0%";
  return `${Math.max(6, (value / max) * 100)}%`;
}

function toCsvValue(value: string | number | boolean | null | undefined): string {
  if (value === null || value === undefined) return "";
  const stringValue = String(value);
  if (/[",\n]/.test(stringValue)) {
    return `"${stringValue.replace(/"/g, '""')}"`;
  }
  return stringValue;
}

function downloadCsv(
  filename: string,
  headers: string[],
  rows: Array<Array<string | number | boolean | null | undefined>>,
) {
  const csv = [headers, ...rows]
    .map((row) => row.map((cell) => toCsvValue(cell)).join(","))
    .join("\n");
  const blob = new Blob([csv], { type: "text/csv;charset=utf-8;" });
  const url = URL.createObjectURL(blob);
  const anchor = document.createElement("a");
  anchor.href = url;
  anchor.download = filename;
  document.body.appendChild(anchor);
  anchor.click();
  document.body.removeChild(anchor);
  URL.revokeObjectURL(url);
  toast.success(`Done: ${filename} downloaded`);
}

function isSlowRun(durationMs: number | undefined): boolean {
  return typeof durationMs === "number" && durationMs >= 500;
}

function isFanoutRun(
  useCrossPartition: boolean | undefined,
  roundTrips: number | undefined,
): boolean {
  return !!useCrossPartition || (typeof roundTrips === "number" && roundTrips > 1);
}

function heatmapRowsCsv(rows: PartitionHeatmapBucket[]) {
  return rows.map((row) => [
    row.partitionKey,
    row.runs,
    row.totalRu.toFixed(4),
    row.avgRu.toFixed(4),
    row.avgDurationMs.toFixed(2),
    row.avgRoundTrips.toFixed(2),
    row.totalOutputDocs,
    row.crossPartition,
  ]);
}

function expensiveRowsCsv(rows: ExpensiveQueryRow[]) {
  return rows.map((row) => [
    row.queryHash,
    row.queryPreview,
    row.runs,
    row.failures,
    row.totalRu.toFixed(4),
    row.avgRu.toFixed(4),
    row.avgLatencyMs.toFixed(2),
    row.p95LatencyMs.toFixed(2),
    row.avgRoundTrips.toFixed(2),
    (row.fanoutRate * 100).toFixed(2),
    row.baselineRu?.toFixed(4) ?? "",
    row.recentRu?.toFixed(4) ?? "",
    row.ruDelta?.toFixed(4) ?? "",
    row.ruDriftRate === null ? "" : (row.ruDriftRate * 100).toFixed(2),
    row.isRegression,
  ]);
}

/** "+34%" / "-12%", or null when there are too few runs to compare. */
function formatDrift(row: ExpensiveQueryRow): string | null {
  if (row.ruDelta === null) return null;
  const sign = row.ruDelta >= 0 ? "+" : "−";
  const magnitude = Math.abs(row.ruDelta);
  if (row.ruDriftRate === null) return `${sign}${magnitude.toFixed(2)} RU`;
  return `${sign}${Math.abs(row.ruDriftRate * 100).toFixed(0)}% RU`;
}

export function InsightsDashboardPanel() {
  const { tabs, activeTabId, queryHistory } = useQueryStore();
  const activeTab = tabs.find((tab) => tab.id === activeTabId);
  const [scope, setScope] = useState<InsightsScope>("container");
  const [window, setWindow] = useState<InsightsWindow>("7d");
  const [onlySlow, setOnlySlow] = useState(false);
  const [onlyFanout, setOnlyFanout] = useState(false);

  const scopedEntries = useMemo(() => {
    if (!activeTab) {
      return [];
    }
    return filterHistory(
      queryHistory,
      {
        connectionId: activeTab.connectionId,
        database: activeTab.database,
        container: activeTab.container,
      },
      scope,
      window,
    );
  }, [
    queryHistory,
    activeTab?.connectionId,
    activeTab?.database,
    activeTab?.container,
    scope,
    window,
    activeTab,
  ]);

  const filteredEntries = useMemo(
    () =>
      scopedEntries.filter((entry) => {
        if (onlySlow && !isSlowRun(entry.durationMs)) return false;
        if (onlyFanout && !isFanoutRun(entry.useCrossPartition, entry.roundTrips)) return false;
        return true;
      }),
    [scopedEntries, onlySlow, onlyFanout],
  );

  const heatmap = useMemo(() => buildPartitionHeatmap(filteredEntries), [filteredEntries]);
  const expensiveQueries = useMemo(
    () => buildExpensiveQueries(filteredEntries, 12),
    [filteredEntries],
  );
  const maxBucketRu = heatmap[0]?.totalRu ?? 0;
  const regressions = expensiveQueries.filter((row) => row.isRegression);

  if (!activeTab) return null;

  return (
    <div className="h-full overflow-auto bg-background px-4 py-3">
      <div className="mb-3 flex flex-wrap items-center gap-2">
        <Select value={scope} onValueChange={(value) => setScope(value as InsightsScope)}>
          <SelectTrigger className="h-8 w-[170px] text-xs">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="container">Current Container</SelectItem>
            <SelectItem value="database">Current Database</SelectItem>
            <SelectItem value="connection">Current Connection</SelectItem>
          </SelectContent>
        </Select>
        <Select value={window} onValueChange={(value) => setWindow(value as InsightsWindow)}>
          <SelectTrigger className="h-8 w-[110px] text-xs">
            <SelectValue />
          </SelectTrigger>
          <SelectContent>
            <SelectItem value="24h">24h</SelectItem>
            <SelectItem value="7d">7d</SelectItem>
            <SelectItem value="30d">30d</SelectItem>
            <SelectItem value="all">All time</SelectItem>
          </SelectContent>
        </Select>
        <label className="inline-flex items-center gap-1 rounded border border-border bg-card px-2 py-1 text-xs">
          <input
            type="checkbox"
            className="h-3.5 w-3.5"
            checked={onlySlow}
            onChange={(e) => setOnlySlow(e.target.checked)}
          />
          Only slow queries
        </label>
        <label className="inline-flex items-center gap-1 rounded border border-border bg-card px-2 py-1 text-xs">
          <input
            type="checkbox"
            className="h-3.5 w-3.5"
            checked={onlyFanout}
            onChange={(e) => setOnlyFanout(e.target.checked)}
          />
          Only fan-out queries
        </label>
        <Button
          size="sm"
          variant="bezel"
          disabled={heatmap.length === 0}
          onClick={() =>
            downloadCsv(
              `insights-heatmap-${scope}-${window}.csv`,
              [
                "partition_key",
                "runs",
                "total_ru",
                "avg_ru",
                "avg_duration_ms",
                "avg_round_trips",
                "total_output_docs",
                "cross_partition",
              ],
              heatmapRowsCsv(heatmap),
            )
          }
        >
          <Download className="mr-1 h-3.5 w-3.5" />
          Heatmap CSV
        </Button>
        <Button
          size="sm"
          variant="bezel"
          disabled={expensiveQueries.length === 0}
          onClick={() =>
            downloadCsv(
              `insights-expensive-queries-${scope}-${window}.csv`,
              [
                "query_hash",
                "query_preview",
                "runs",
                "failures",
                "total_ru",
                "avg_ru",
                "avg_latency_ms",
                "p95_latency_ms",
                "avg_round_trips",
                "fanout_rate_percent",
                "baseline_ru",
                "recent_ru",
                "ru_delta",
                "ru_drift_percent",
                "regression",
              ],
              expensiveRowsCsv(expensiveQueries),
            )
          }
        >
          <Download className="mr-1 h-3.5 w-3.5" />
          Queries CSV
        </Button>
        <div className="text-xs text-muted-foreground">
          {filteredEntries.length} / {scopedEntries.length} query runs shown
        </div>
      </div>

      <div className="grid gap-3 lg:grid-cols-2">
        <div className="rounded-md border border-border bg-card p-3">
          <div className="mb-2 flex items-center justify-between">
            <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
              Partition Heatmap
            </div>
            <Badge variant="outline" className="text-[10px]">
              RU by partition usage
            </Badge>
          </div>
          {heatmap.length === 0 ? (
            <div className="py-6 text-xs text-muted-foreground">
              Not enough query history for this scope yet.
            </div>
          ) : (
            <div className="space-y-2">
              {heatmap.map((bucket) => (
                <div
                  key={bucket.partitionKey}
                  className="rounded border border-border bg-card px-2 py-1.5"
                >
                  <div className="flex items-center justify-between gap-2">
                    <div className="truncate text-xs font-medium">{bucket.partitionKey}</div>
                    <div className="text-[11px] text-muted-foreground">
                      {bucket.totalRu.toFixed(2)} RU
                    </div>
                  </div>
                  <div className="mt-1 h-1.5 rounded bg-muted">
                    <div
                      className={
                        bucket.crossPartition
                          ? "h-full rounded bg-amber-500"
                          : "h-full rounded bg-cosmic-cyan"
                      }
                      style={{ width: barWidth(bucket.totalRu, maxBucketRu) }}
                    />
                  </div>
                  <div className="mt-1 grid grid-cols-4 gap-1 text-[10px] text-muted-foreground">
                    <span>{bucket.runs} runs</span>
                    <span>{bucket.avgRu.toFixed(2)} avg RU</span>
                    <span>{bucket.avgDurationMs.toFixed(0)} ms avg</span>
                    <span>{bucket.avgRoundTrips.toFixed(1)} trips</span>
                  </div>
                </div>
              ))}
            </div>
          )}
        </div>

        <div className="rounded-md border border-border bg-card p-3">
          <div className="mb-2 flex items-center justify-between">
            <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
              Top Expensive Queries
            </div>
            {regressions.length > 0 ? (
              <Badge
                variant="outline"
                className="border-destructive/40 text-[10px] text-destructive"
              >
                {regressions.length} RU {regressions.length === 1 ? "regression" : "regressions"}
              </Badge>
            ) : (
              <Badge variant="outline" className="text-[10px]">
                Ranked by total RU
              </Badge>
            )}
          </div>
          {expensiveQueries.length === 0 ? (
            <div className="py-6 text-xs text-muted-foreground">
              Run more queries to build cost rankings.
            </div>
          ) : (
            <div className="space-y-2">
              {expensiveQueries.map((row) => {
                const drift = formatDrift(row);
                return (
                  <div key={row.queryHash} className="rounded border border-border bg-card p-2">
                    <div className="flex items-center justify-between gap-2">
                      <div className="truncate font-mono text-[11px]">{row.queryPreview}</div>
                      <div className="flex shrink-0 items-center gap-1.5">
                        {drift && (
                          <span
                            // The drift is only worth colouring when it crossed the
                            // regression thresholds; below them it is noise.
                            className={
                              row.isRegression
                                ? "rounded bg-destructive/10 px-1 py-0.5 text-[10px] font-medium text-destructive"
                                : "text-[10px] text-muted-foreground"
                            }
                            title={`${row.baselineRu?.toFixed(2)} RU baseline → ${row.recentRu?.toFixed(2)} RU recent`}
                          >
                            {drift}
                          </span>
                        )}
                        <div className="text-xs font-semibold">{row.totalRu.toFixed(2)} RU</div>
                      </div>
                    </div>
                    <div className="mt-1 grid grid-cols-5 gap-1 text-[10px] text-muted-foreground">
                      <span>{row.runs} runs</span>
                      <span>{row.avgRu.toFixed(2)} avg RU</span>
                      <span>{row.p95LatencyMs.toFixed(0)} p95 ms</span>
                      <span>{(row.fanoutRate * 100).toFixed(0)}% fan-out</span>
                      <span>{row.avgRoundTrips.toFixed(1)} trips</span>
                    </div>
                    {row.failures > 0 && (
                      <div className="mt-1 text-[10px] text-destructive">
                        {row.failures} failed runs
                      </div>
                    )}
                  </div>
                );
              })}
            </div>
          )}
        </div>
      </div>
    </div>
  );
}
