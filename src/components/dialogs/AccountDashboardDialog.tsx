/**
 * The account-wide metric view, the one the Azure portal puts on a Cosmos DB
 * account's overview blade.
 *
 * The Usage dialog answers "how is this container doing"; this answers "which
 * of my collections is the problem", which needs the same metrics split by
 * collection and by status code across the whole account.
 */

import { AlertTriangle, LayoutDashboard, RefreshCw } from "lucide-react";
import { useEffect, useState } from "react";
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
import { useAsyncAction } from "@/hooks/useAsyncAction";
import {
  bucketCount,
  DASHBOARD_RANGES,
  type DashboardRange,
  formatValue,
  headlineLabel,
  panelScale,
  polylinePoints,
  seriesColor,
  timeExtent,
} from "@/lib/accountDashboard";
import * as commands from "@/lib/commands";
import type { AccountDashboard, DashboardPanel } from "@/lib/types";

interface AccountDashboardDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  connectionId: string;
  connectionName: string;
}

const PLOT_WIDTH = 560;
const PLOT_HEIGHT = 120;

function PanelChart({ panel }: { panel: DashboardPanel }) {
  const { max } = panelScale(panel);
  const buckets = bucketCount(panel);
  const extent = timeExtent(panel);

  return (
    <div className="rounded-md border bg-card p-3">
      <div className="mb-1 flex flex-wrap items-baseline justify-between gap-2">
        <h3 className="text-sm font-medium">{panel.title}</h3>
        <Badge variant="outline" className="font-mono text-[10px]">
          {panel.interval}
        </Badge>
      </div>
      <p className="mb-2 text-xs text-muted-foreground">{panel.subtitle}</p>

      {panel.series.length === 0 ? (
        <div className="py-8 text-center text-xs text-muted-foreground">
          No datapoints in this window.
        </div>
      ) : (
        <>
          <svg
            className="h-28 w-full overflow-visible"
            viewBox={`0 0 ${PLOT_WIDTH} ${PLOT_HEIGHT}`}
            role="img"
            aria-label={`${panel.title} over time`}
          >
            <title>{panel.title}</title>
            <line
              x1="0"
              y1={PLOT_HEIGHT}
              x2={PLOT_WIDTH}
              y2={PLOT_HEIGHT}
              className="stroke-border"
            />
            <line
              x1="0"
              y1={PLOT_HEIGHT / 2}
              x2={PLOT_WIDTH}
              y2={PLOT_HEIGHT / 2}
              className="stroke-border/60"
              strokeDasharray="3 3"
            />
            {panel.series.map((series, index) => (
              <polyline
                key={series.label}
                points={polylinePoints(series, max, PLOT_WIDTH, PLOT_HEIGHT, buckets)}
                fill="none"
                stroke={seriesColor(index)}
                strokeWidth="2"
                strokeLinecap="round"
                strokeLinejoin="round"
              />
            ))}
          </svg>

          <div className="mt-1 flex justify-between text-[10px] text-muted-foreground">
            <span>{extent?.start ?? ""}</span>
            <span>{formatValue(max, panel.unit)} full scale</span>
            <span>{extent?.end ?? ""}</span>
          </div>

          <dl className="mt-2 space-y-1">
            {panel.series.map((series, index) => (
              <div key={series.label} className="flex items-center gap-2 text-xs">
                <span
                  aria-hidden
                  className="h-2 w-2 shrink-0 rounded-full"
                  style={{ background: seriesColor(index) }}
                />
                <dt className="min-w-0 flex-1 truncate text-muted-foreground">{series.label}</dt>
                <dd className="shrink-0 font-medium tabular-nums">
                  {formatValue(series.headline, panel.unit)}
                  <span className="ml-1 text-[10px] font-normal text-muted-foreground">
                    {headlineLabel(panel)}
                  </span>
                </dd>
              </div>
            ))}
          </dl>

          {panel.series_truncated > 0 && (
            <p className="mt-2 text-[10px] text-muted-foreground">
              {panel.series_truncated} more not shown.
            </p>
          )}
        </>
      )}
    </div>
  );
}

export function AccountDashboardDialog({
  open,
  onOpenChange,
  connectionId,
  connectionName,
}: AccountDashboardDialogProps) {
  const [range, setRange] = useState<DashboardRange>("PT24H");
  const [dashboard, setDashboard] = useState<AccountDashboard | null>(null);

  const load = useAsyncAction(
    async (window: DashboardRange) => {
      const result = await commands.getAccountDashboard({
        connection_id: connectionId,
        timespan: window,
        interval: DASHBOARD_RANGES[window].interval,
      });
      setDashboard(result);
      return result;
    },
    { errorMessage: "Failed to load the account dashboard" },
  );

  useEffect(() => {
    if (!open) return;
    setDashboard(null);
    void load.run(range);
  }, [open, range, load.run]);

  return (
    <Dialog open={open} onOpenChange={onOpenChange}>
      <DialogContent className="flex max-h-[min(90vh,calc(100dvh-2rem))] flex-col overflow-hidden sm:max-w-5xl">
        <DialogHeader className="shrink-0">
          <DialogTitle className="flex items-center gap-2">
            <LayoutDashboard className="h-4 w-4 text-cosmic-cyan" />
            Account dashboard
          </DialogTitle>
          <DialogDescription>{dashboard?.account_name ?? connectionName}</DialogDescription>
        </DialogHeader>

        <div className="flex shrink-0 items-center justify-end gap-2">
          <Select value={range} onValueChange={(value) => setRange(value as DashboardRange)}>
            <SelectTrigger size="sm" className="w-32">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {Object.entries(DASHBOARD_RANGES).map(([value, { label }]) => (
                <SelectItem key={value} value={value}>
                  {label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Button
            variant="bezel"
            size="sm"
            onClick={() => void load.run(range)}
            disabled={load.isPending}
          >
            <RefreshCw className={`h-4 w-4 ${load.isPending ? "animate-spin" : ""}`} />
            Refresh
          </Button>
        </div>

        {load.error && (
          <div className="flex shrink-0 gap-2 rounded-md border border-amber-500/30 bg-amber-500/10 p-3 text-sm text-amber-800 dark:text-amber-200">
            <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
            <span>{load.error}</span>
          </div>
        )}

        <section
          // biome-ignore lint/a11y/noNoninteractiveTabindex: a scroll container must be focusable, or its content is unreachable without a mouse
          tabIndex={0}
          aria-label="Account metrics"
          className="min-h-0 flex-1 overflow-y-auto pr-1"
        >
          {load.isPending && !dashboard && (
            <div className="py-10 text-center text-sm text-muted-foreground">
              Reading Azure Monitor...
            </div>
          )}

          <div className="grid gap-3 lg:grid-cols-2">
            {dashboard?.panels.map((panel) => (
              <PanelChart key={panel.id} panel={panel} />
            ))}
          </div>

          {/* Quiet, and last: a panel that could not be read is a gap in the
              view, and a gap that is not named reads as "nothing to report". */}
          {dashboard && dashboard.degraded.length > 0 && (
            <div className="mt-3 rounded-md border border-dashed p-3 text-xs text-muted-foreground">
              <div className="mb-1 font-medium">Not available for this account</div>
              <ul className="list-inside list-disc space-y-1">
                {dashboard.degraded.map((note) => (
                  <li key={note}>{note}</li>
                ))}
              </ul>
            </div>
          )}
        </section>

        <DialogFooter className="shrink-0">
          <Badge variant="outline">{dashboard?.panels.length ?? 0} panels</Badge>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
