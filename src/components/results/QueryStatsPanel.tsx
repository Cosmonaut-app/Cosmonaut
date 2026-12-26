import { useMemo } from "react";
import { formatBytes } from "@/lib/format";
import { useQueryStore } from "@/stores/queryStore";

function formatMs(value: number): string {
  return `${value.toFixed(3)} ms`;
}

function statRow(label: string, value: string) {
  return (
    <div className="flex items-center justify-between py-1">
      <span className="text-xs text-muted-foreground">{label}</span>
      <span className="font-mono text-xs">{value}</span>
    </div>
  );
}

export function QueryStatsPanel() {
  const activeTab = useQueryStore((s) => s.tabs.find((t) => t.id === s.activeTabId));
  const result = activeTab?.result;
  const stats = result?.query_stats;
  const derived = useMemo(() => {
    if (!result || !stats) {
      return {
        ruPerOutputDoc: 0,
        bytesPerRu: 0,
        indexHitRate: 0,
        avgOutputDocSize: 0,
      };
    }
    const outputCount = Math.max(stats.output_document_count, 1);
    const retrievedCount = Math.max(stats.retrieved_document_count, 1);
    return {
      ruPerOutputDoc: result.request_charge / outputCount,
      bytesPerRu: stats.output_document_size / Math.max(result.request_charge, 0.000001),
      indexHitRate: (stats.index_hit_document_count / retrievedCount) * 100,
      avgOutputDocSize: stats.output_document_size / outputCount,
    };
  }, [result?.request_charge, stats, result]);

  if (!result || !stats) return null;

  return (
    <div className="h-full overflow-auto bg-background px-4 py-3">
      <div className="grid gap-3 md:grid-cols-3">
        <div className="rounded-md border border-border bg-card p-3">
          <div className="text-[11px] uppercase tracking-wide text-muted-foreground">
            Request Charge
          </div>
          <div className="mt-1 text-lg font-semibold">{stats.request_charge.toFixed(2)} RUs</div>
          <div className="mt-2 text-[11px] text-muted-foreground">
            Showing results {stats.showing_results_from} - {stats.showing_results_to}
          </div>
        </div>
        <div className="rounded-md border border-border bg-card p-3">
          <div className="text-[11px] uppercase tracking-wide text-muted-foreground">
            Round Trips
          </div>
          <div className="mt-1 text-lg font-semibold">{stats.round_trips}</div>
          <div className="mt-2 text-[11px] text-muted-foreground">
            {stats.has_more_results ? "More results available" : "Query fully materialized"}
          </div>
        </div>
        <div className="rounded-md border border-border bg-card p-3">
          <div className="text-[11px] uppercase tracking-wide text-muted-foreground">
            Activity ID
          </div>
          <div className="mt-1 truncate font-mono text-xs">
            {stats.activity_id && stats.activity_id.length > 0 ? stats.activity_id : "n/a"}
          </div>
          <div className="mt-2 text-[11px] text-muted-foreground">Use for support correlation</div>
        </div>
      </div>

      <div className="mt-4 grid gap-3 lg:grid-cols-2">
        <div className="rounded-md border border-border bg-card p-3">
          <div className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
            Document Metrics
          </div>
          {statRow("Retrieved document count", `${stats.retrieved_document_count}`)}
          {statRow("Retrieved document size", formatBytes(stats.retrieved_document_size))}
          {statRow("Output document count", `${stats.output_document_count}`)}
          {statRow("Output document size", formatBytes(stats.output_document_size))}
          {statRow("Index hit document count", `${stats.index_hit_document_count}`)}
        </div>

        <div className="rounded-md border border-border bg-card p-3">
          <div className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
            Time Breakdown
          </div>
          {statRow("Index lookup time", formatMs(stats.index_lookup_time_ms))}
          {statRow("Document load time", formatMs(stats.document_load_time_ms))}
          {statRow("Query engine execution time", formatMs(stats.query_engine_execution_time_ms))}
          {statRow(
            "System function execution time",
            formatMs(stats.system_function_execution_time_ms),
          )}
          {statRow(
            "User defined function execution time",
            formatMs(stats.user_defined_function_execution_time_ms),
          )}
          {statRow("Document write time", formatMs(stats.document_write_time_ms))}
        </div>
      </div>

      <div className="mt-4 rounded-md border border-border bg-card p-3">
        <div className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
          Efficiency Indicators
        </div>
        <div className="grid gap-2 sm:grid-cols-2 lg:grid-cols-4">
          <div className="rounded border border-border bg-card px-2 py-1.5">
            <div className="text-[11px] text-muted-foreground">RU per output doc</div>
            <div className="font-mono text-sm">{derived.ruPerOutputDoc.toFixed(3)}</div>
          </div>
          <div className="rounded border border-border bg-card px-2 py-1.5">
            <div className="text-[11px] text-muted-foreground">Output bytes per RU</div>
            <div className="font-mono text-sm">{derived.bytesPerRu.toFixed(1)}</div>
          </div>
          <div className="rounded border border-border bg-card px-2 py-1.5">
            <div className="text-[11px] text-muted-foreground">Index hit rate</div>
            <div className="font-mono text-sm">{derived.indexHitRate.toFixed(1)}%</div>
          </div>
          <div className="rounded border border-border bg-card px-2 py-1.5">
            <div className="text-[11px] text-muted-foreground">Avg output doc size</div>
            <div className="font-mono text-sm">
              {formatBytes(Math.round(derived.avgOutputDocSize))}
            </div>
          </div>
        </div>
      </div>
    </div>
  );
}
