import { Activity, AlertTriangle, BarChart3, Database, RefreshCw, Server } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { LoadAdvisorPanel } from "@/components/dialogs/LoadAdvisorPanel";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { Separator } from "@/components/ui/separator";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import type { AdvisorRange } from "@/lib/loadAdvisor";
import type { LoadAction, LoadReport, UsageMetricPoint, UsageMetricsResponse } from "@/lib/types";

interface UsageMetricsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  connectionId: string;
  database: string;
  container?: string;
  /** Advisor actions the caller can open. Anything else is shown as advice only. */
  supportedActions?: LoadAction[];
  onAction?: (action: LoadAction) => void;
}

type TimeRange = "PT1H" | "PT6H" | "PT24H" | "P7D";

/**
 * Metric names to ask for. Both spellings of the request counter are named
 * because accounts differ over which one they publish; the backend drops the
 * ones this account does not have before sending the request.
 */
const REQUESTED_METRICS = [
  "TotalRequestUnits",
  "NormalizedRUConsumption",
  "TotalRequests",
  "TotalRequestsPreview",
  "DataUsage",
  "IndexUsage",
];

/**
 * Cards to draw, one per canonical metric.
 *
 * Points are grouped by canonical name, and `TotalRequestsPreview` folds into
 * `TotalRequests` — so a card keyed on the preview spelling could never match a
 * point and sat at zero forever, next to a Requests card holding the same data.
 */
const CHARTED_METRICS = [
  "TotalRequestUnits",
  "NormalizedRUConsumption",
  "TotalRequests",
  "DataUsage",
  "IndexUsage",
];

const TIME_RANGE_LABELS: Record<TimeRange, string> = {
  PT1H: "1 hour",
  PT6H: "6 hours",
  PT24H: "24 hours",
  P7D: "7 days",
};

const INTERVALS: Record<TimeRange, string> = {
  PT1H: "PT5M",
  PT6H: "PT5M",
  PT24H: "PT1H",
  P7D: "PT1H",
};

function canonicalMetricName(metric: string) {
  const normalized = metric.toLowerCase().replace(/[^a-z0-9]/g, "");
  if (
    normalized === "totalrequests" ||
    normalized === "totalrequestspreview" ||
    normalized === "requestcount" ||
    normalized === "sqlrequests"
  ) {
    return "TotalRequests";
  }
  if (normalized === "totalrequestunits" || normalized === "requestunits") {
    return "TotalRequestUnits";
  }
  if (normalized === "normalizedruconsumption") return "NormalizedRUConsumption";
  if (normalized === "datausage") return "DataUsage";
  if (normalized === "indexusage") return "IndexUsage";
  return metric;
}

function metricValue(point: UsageMetricPoint) {
  return point.total ?? point.average ?? point.maximum ?? point.count ?? 0;
}

function formatMetricValue(value: number, metric: string) {
  if (metric === "NormalizedRUConsumption") return `${value.toFixed(1)}%`;
  if (metric === "DataUsage" || metric === "IndexUsage") {
    if (value >= 1024 ** 3) return `${(value / 1024 ** 3).toFixed(2)} GB`;
    if (value >= 1024 ** 2) return `${(value / 1024 ** 2).toFixed(1)} MB`;
    return `${Math.round(value).toLocaleString()} B`;
  }
  return Math.round(value).toLocaleString();
}

function metricLabel(metric: string) {
  if (metric === "TotalRequestUnits") return "RU consumed";
  if (metric === "NormalizedRUConsumption") return "Normalized RU";
  if (metric === "TotalRequests") return "Requests";
  if (metric === "DataUsage") return "Data";
  if (metric === "IndexUsage") return "Index";
  return metric;
}

function summarize(points: UsageMetricPoint[], metric: string) {
  const values = points.map(metricValue);
  if (values.length === 0) return 0;
  if (metric === "NormalizedRUConsumption" || metric === "DataUsage" || metric === "IndexUsage") {
    return Math.max(...values);
  }
  return values.reduce((sum, value) => sum + value, 0);
}

/**
 * Per-datapoint spread for one metric.
 *
 * The headline number is a total (or a peak, for gauges like storage), which
 * hides how the window behaved: a 24h RU total says nothing about whether the
 * load was flat or spiked into throttling. min/avg/max over the datapoints is
 * what makes a regression visible.
 */
export function metricStats(points: UsageMetricPoint[]) {
  const values = points.map(metricValue);
  // One datapoint has no spread to report — min, avg and max would all repeat
  // the headline number.
  if (values.length < 2) return null;

  return {
    min: Math.min(...values),
    max: Math.max(...values),
    avg: values.reduce((sum, value) => sum + value, 0) / values.length,
  };
}

function chartPath(points: UsageMetricPoint[]) {
  if (points.length === 0) return "";
  const width = 520;
  const height = 132;
  const values = points.map(metricValue);
  const min = Math.min(...values);
  const max = Math.max(...values);
  const span = max - min || 1;

  return points
    .map((point, index) => {
      const x = points.length === 1 ? width : (index / (points.length - 1)) * width;
      const y = height - ((metricValue(point) - min) / span) * height;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
}

function MiniLineChart({ points, metric }: { points: UsageMetricPoint[]; metric: string }) {
  const path = chartPath(points);
  const values = points.map(metricValue);
  const max = values.length > 0 ? Math.max(...values) : 0;

  return (
    <div className="h-40 rounded-md border bg-muted/20 p-3">
      <div className="mb-2 flex items-center justify-between text-xs text-muted-foreground">
        <span>{points.length.toLocaleString()} points</span>
        <span>{formatMetricValue(max, metric)} peak</span>
      </div>
      <svg className="h-28 w-full overflow-visible" viewBox="0 0 520 132" role="img">
        <title>{metricLabel(metric)}</title>
        <line x1="0" y1="132" x2="520" y2="132" className="stroke-border" />
        <line x1="0" y1="66" x2="520" y2="66" className="stroke-border/70" />
        {path ? (
          <polyline
            points={path}
            fill="none"
            stroke="currentColor"
            strokeLinecap="round"
            strokeLinejoin="round"
            strokeWidth="2.5"
            className="text-cosmic-cyan"
          />
        ) : (
          <text x="260" y="70" textAnchor="middle" className="fill-muted-foreground text-xs">
            No data
          </text>
        )}
      </svg>
    </div>
  );
}

function MetricCard({ metric, points }: { metric: string; points: UsageMetricPoint[] }) {
  const value = summarize(points, metric);
  const stats = metricStats(points);

  return (
    <div className="rounded-md border p-3">
      <div className="mb-2 flex items-center justify-between gap-2">
        <div className="flex items-center gap-2 text-sm font-medium">
          <BarChart3 className="h-4 w-4 text-cosmic-cyan" />
          {metricLabel(metric)}
        </div>
        <Badge variant="outline">{formatMetricValue(value, metric)}</Badge>
      </div>
      <MiniLineChart points={points} metric={metric} />
      {stats && (
        <dl
          // Labelled so the summary can be addressed on its own, next to a
          // chart whose numbers repeat.
          aria-label={`${metricLabel(metric)} spread`}
          className="mt-2 grid grid-cols-3 gap-2 text-xs"
        >
          {(
            [
              ["min", stats.min],
              ["avg", stats.avg],
              ["max", stats.max],
            ] as const
          ).map(([label, statValue]) => (
            <div key={label} className="rounded border bg-muted/20 px-2 py-1">
              <dt className="text-muted-foreground">{label}</dt>
              <dd className="font-medium">{formatMetricValue(statValue, metric)}</dd>
            </div>
          ))}
        </dl>
      )}
    </div>
  );
}

export function UsageMetricsDialog({
  open,
  onOpenChange,
  connectionId,
  database,
  container,
  supportedActions,
  onAction,
}: UsageMetricsDialogProps) {
  const [timeRange, setTimeRange] = useState<TimeRange>("PT24H");
  const [metrics, setMetrics] = useState<UsageMetricsResponse | null>(null);
  const [tab, setTab] = useState<"charts" | "advisor">("charts");
  // Held here rather than in the panel so switching tabs does not re-run the
  // analysis, which costs two more Azure Monitor reads every time.
  const [advisorRange, setAdvisorRange] = useState<AdvisorRange>("PT24H");
  const [report, setReport] = useState<LoadReport | null>(null);

  // The hook already tracks the failure message, which this dialog renders inline
  // in addition to the toast.
  const loadMetrics = useAsyncAction(
    async (range: TimeRange) => {
      const response = await commands.getUsageMetrics({
        connection_id: connectionId,
        database,
        container: container ?? null,
        timespan: range,
        interval: INTERVALS[range],
        metrics: REQUESTED_METRICS,
      });
      setMetrics(response);
      return response;
    },
    { errorMessage: "Failed to load usage metrics" },
  );

  // The range is passed in rather than closed over so that picking a new one
  // reloads: previously it changed the label and left the charts showing the
  // previous window until Refresh was pressed.
  useEffect(() => {
    if (!open || tab !== "charts") return;
    setMetrics(null);
    void loadMetrics.run(timeRange);
  }, [open, tab, timeRange, loadMetrics.run]);

  const pointsByMetric = useMemo(() => {
    const grouped = new Map<string, UsageMetricPoint[]>();
    for (const point of metrics?.points ?? []) {
      const metric = canonicalMetricName(point.metric);
      const points = grouped.get(metric) ?? [];
      points.push(point);
      grouped.set(metric, points);
    }
    for (const points of grouped.values()) {
      points.sort((a, b) => a.timestamp.localeCompare(b.timestamp));
    }
    return grouped;
  }, [metrics]);

  const throttlePoints = useMemo(
    () =>
      (metrics?.points ?? []).filter(
        (point) =>
          canonicalMetricName(point.metric) === "TotalRequests" && point.status_code === "429",
      ),
    [metrics],
  );

  const metricDiagnostics = useMemo(() => {
    const counts = new Map<string, number>();
    for (const point of metrics?.points ?? []) {
      counts.set(point.metric, (counts.get(point.metric) ?? 0) + 1);
    }
    return [...counts.entries()].sort(([a], [b]) => a.localeCompare(b));
  }, [metrics]);

  const scopeLabel = container ? `${database} / ${container}` : database;

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      {/*
        Flex column with a single scrolling region: the scope line, range picker
        and footer stay put while the charts scroll. `overflow-hidden` keeps the
        dialog's own scrollbar out of the way so there is only ever one.
      */}
      <DialogContent className="flex max-h-[min(90vh,calc(100dvh-2rem))] flex-col overflow-hidden sm:max-w-5xl">
        <DialogHeader className="shrink-0">
          <DialogTitle className="flex items-center gap-2">
            <Activity className="h-4 w-4 text-cosmic-cyan" />
            Usage
          </DialogTitle>
          <DialogDescription>{scopeLabel}</DialogDescription>
        </DialogHeader>

        <Tabs
          value={tab}
          onValueChange={(value) => setTab(value as "charts" | "advisor")}
          className="flex min-h-0 flex-1 flex-col gap-3"
        >
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-3">
            <div className="flex min-w-0 items-center gap-2">
              {container ? (
                <Server className="h-4 w-4 shrink-0 text-cosmic-violet" />
              ) : (
                <Database className="h-4 w-4 shrink-0 text-cosmic-cyan" />
              )}
              <span className="truncate text-sm text-muted-foreground">
                {metrics?.resource.account_name ?? "Azure Monitor"}
              </span>
            </div>

            <TabsList>
              <TabsTrigger value="charts">Charts</TabsTrigger>
              <TabsTrigger value="advisor">Advisor</TabsTrigger>
            </TabsList>
          </div>

          <TabsContent
            value="charts"
            className="flex min-h-0 flex-1 flex-col gap-3 data-[state=inactive]:hidden"
          >
            <div className="flex shrink-0 items-center justify-end gap-2">
              <Select value={timeRange} onValueChange={(value) => setTimeRange(value as TimeRange)}>
                <SelectTrigger size="sm" className="w-32">
                  <SelectValue />
                </SelectTrigger>
                <SelectContent>
                  {Object.entries(TIME_RANGE_LABELS).map(([value, label]) => (
                    <SelectItem key={value} value={value}>
                      {label}
                    </SelectItem>
                  ))}
                </SelectContent>
              </Select>
              <Button
                variant="bezel"
                size="sm"
                onClick={() => void loadMetrics.run(timeRange)}
                disabled={loadMetrics.isPending}
              >
                <RefreshCw className={`h-4 w-4 ${loadMetrics.isPending ? "animate-spin" : ""}`} />
                Refresh
              </Button>
            </div>

            {loadMetrics.error && (
              <div className="flex shrink-0 gap-2 rounded-md border border-amber-500/30 bg-amber-500/10 p-3 text-sm text-amber-800 dark:text-amber-200">
                <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
                <span>{loadMetrics.error}</span>
              </div>
            )}

            <Separator className="shrink-0" />

            <section
              // biome-ignore lint/a11y/noNoninteractiveTabindex: a scroll container must be focusable, or its content is unreachable without a mouse
              tabIndex={0}
              aria-label="Usage metrics"
              className="min-h-0 flex-1 overflow-y-auto pr-1"
            >
              <div className="grid gap-3 lg:grid-cols-2">
                {CHARTED_METRICS.map((metric) => (
                  <MetricCard
                    key={metric}
                    metric={metric}
                    points={pointsByMetric.get(metric) ?? []}
                  />
                ))}
              </div>

              {throttlePoints.length > 0 && (
                <div className="mt-3 rounded-md border border-destructive/30 bg-destructive/5 p-3 text-sm">
                  <div className="font-medium text-destructive">
                    429 throttles found in {throttlePoints.length.toLocaleString()} metric points
                  </div>
                </div>
              )}

              {/* A metric Azure refused and a metric with no traffic both draw
                  a flat zero. Saying which is which is the difference between a
                  finding and a wrong conclusion. */}
              {metrics?.notes && metrics.notes.length > 0 && (
                <div className="mt-3 rounded-md border border-dashed p-3 text-xs text-muted-foreground">
                  <div className="mb-1 font-medium">Not measured</div>
                  <ul className="list-inside list-disc space-y-1">
                    {metrics.notes.map((note) => (
                      <li key={note}>{note}</li>
                    ))}
                  </ul>
                </div>
              )}

              {metrics && (
                <div className="mt-3 rounded-md border p-3">
                  <div className="mb-2 text-sm font-medium">Returned metrics</div>
                  {metricDiagnostics.length > 0 ? (
                    <div className="flex flex-wrap gap-2">
                      {metricDiagnostics.map(([metric, count]) => (
                        <Badge key={metric} variant="outline">
                          {metric}: {count.toLocaleString()}
                        </Badge>
                      ))}
                    </div>
                  ) : (
                    <div className="text-sm text-muted-foreground">
                      Azure Monitor returned no datapoints for this scope and time range.
                    </div>
                  )}
                </div>
              )}

              {loadMetrics.isPending && !metrics && (
                <div className="py-10 text-center text-sm text-muted-foreground">
                  Loading Azure Monitor metrics...
                </div>
              )}
            </section>
          </TabsContent>

          <TabsContent
            value="advisor"
            className="min-h-0 flex-1 overflow-y-auto pr-1 data-[state=inactive]:hidden"
          >
            <LoadAdvisorPanel
              connectionId={connectionId}
              database={database}
              container={container}
              range={advisorRange}
              onRangeChange={setAdvisorRange}
              report={report}
              onReport={setReport}
              supportedActions={supportedActions}
              onAction={onAction}
            />
          </TabsContent>
        </Tabs>

        <DialogFooter className="shrink-0">
          <Badge variant="outline">
            {metrics?.points.length.toLocaleString() ?? 0} metric points
          </Badge>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
