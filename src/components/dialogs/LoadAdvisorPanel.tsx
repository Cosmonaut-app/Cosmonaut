/**
 * Reads a scope's Azure Monitor load and says what the numbers mean.
 *
 * The charts next door answer "what happened"; this answers "what should I do",
 * which is the part that needs someone to already know that normalized RU is
 * per partition and that index storage is paid for on every write.
 */

import { AlertTriangle, CheckCircle2, Info, RefreshCw, TriangleAlert } from "lucide-react";
import { useEffect } from "react";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import {
  Select,
  SelectContent,
  SelectItem,
  SelectTrigger,
  SelectValue,
} from "@/components/ui/select";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import {
  ACTION_LABEL,
  ADVISOR_RANGES,
  type AdvisorRange,
  isHealthy,
  SEVERITY_LABEL,
  summaryStats,
} from "@/lib/loadAdvisor";
import type { LoadAction, LoadFinding, LoadReport, LoadSeverity } from "@/lib/types";

interface LoadAdvisorPanelProps {
  connectionId: string;
  database: string;
  container?: string;
  range: AdvisorRange;
  onRangeChange: (range: AdvisorRange) => void;
  report: LoadReport | null;
  onReport: (report: LoadReport | null) => void;
  /** Actions this screen can actually open. Anything else renders as advice only. */
  supportedActions?: LoadAction[];
  onAction?: (action: LoadAction) => void;
}

const SEVERITY_STYLE: Record<LoadSeverity, { border: string; text: string }> = {
  critical: { border: "border-destructive/40 bg-destructive/5", text: "text-destructive" },
  warning: {
    border: "border-amber-500/40 bg-amber-500/5",
    text: "text-amber-700 dark:text-amber-300",
  },
  info: { border: "border-border bg-muted/20", text: "text-muted-foreground" },
};

function SeverityIcon({ severity }: { severity: LoadSeverity }) {
  const className = `h-4 w-4 shrink-0 ${SEVERITY_STYLE[severity].text}`;
  if (severity === "critical") return <TriangleAlert className={className} />;
  if (severity === "warning") return <AlertTriangle className={className} />;
  return <Info className={className} />;
}

function FindingCard({
  finding,
  supportedActions,
  onAction,
}: {
  finding: LoadFinding;
  supportedActions: LoadAction[];
  onAction?: (action: LoadAction) => void;
}) {
  const style = SEVERITY_STYLE[finding.severity];
  const action = finding.action ?? null;
  const actionLabel = action ? ACTION_LABEL[action] : undefined;
  const canAct = !!action && !!actionLabel && !!onAction && supportedActions.includes(action);

  return (
    <article className={`rounded-md border p-3 ${style.border}`}>
      <div className="flex items-start gap-2">
        <SeverityIcon severity={finding.severity} />
        <div className="min-w-0 flex-1">
          <div className="flex flex-wrap items-center gap-2">
            <h4 className="text-sm font-medium">{finding.title}</h4>
            <Badge variant="outline" className={style.text}>
              {SEVERITY_LABEL[finding.severity]}
            </Badge>
          </div>
          <p className="mt-1 text-sm text-muted-foreground">{finding.detail}</p>
          <p className="mt-2 text-sm">{finding.recommendation}</p>

          {finding.evidence.length > 0 && (
            <dl className="mt-2 flex flex-wrap gap-2 text-xs">
              {finding.evidence.map((item) => (
                <div key={item.label} className="rounded border bg-card px-2 py-1">
                  <dt className="inline text-muted-foreground">{item.label}: </dt>
                  <dd className="inline font-medium">{item.value}</dd>
                </div>
              ))}
            </dl>
          )}

          {canAct && (
            <Button variant="bezel" size="sm" className="mt-3" onClick={() => onAction?.(action)}>
              {actionLabel}
            </Button>
          )}
        </div>
      </div>
    </article>
  );
}

export function LoadAdvisorPanel({
  connectionId,
  database,
  container,
  range,
  onRangeChange,
  report,
  onReport,
  supportedActions = [],
  onAction,
}: LoadAdvisorPanelProps) {
  const analyze = useAsyncAction(
    async (window: AdvisorRange) => {
      const result = await commands.analyzeClusterLoad({
        connection_id: connectionId,
        database,
        container: container ?? null,
        timespan: window,
        interval: ADVISOR_RANGES[window].interval,
      });
      onReport(result);
      return result;
    },
    { errorMessage: "Failed to analyze load" },
  );

  // The window is passed in rather than closed over, so changing it reloads
  // instead of relabelling a report built from the previous one.
  useEffect(() => {
    onReport(null);
    void analyze.run(range);
  }, [range, analyze.run, onReport]);

  return (
    <div className="space-y-3">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="flex flex-wrap gap-2">
          {report?.summary &&
            summaryStats(report.summary).map((stat) => (
              <div key={stat.label} className="rounded-md border bg-muted/20 px-2 py-1 text-xs">
                <span className="text-muted-foreground">{stat.label} </span>
                <span className="font-medium">{stat.value}</span>
              </div>
            ))}
        </div>

        <div className="flex items-center gap-2">
          <Select value={range} onValueChange={(value) => onRangeChange(value as AdvisorRange)}>
            <SelectTrigger size="sm" className="w-32">
              <SelectValue />
            </SelectTrigger>
            <SelectContent>
              {Object.entries(ADVISOR_RANGES).map(([value, { label }]) => (
                <SelectItem key={value} value={value}>
                  {label}
                </SelectItem>
              ))}
            </SelectContent>
          </Select>
          <Button
            variant="bezel"
            size="sm"
            onClick={() => void analyze.run(range)}
            disabled={analyze.isPending}
          >
            <RefreshCw className={`h-4 w-4 ${analyze.isPending ? "animate-spin" : ""}`} />
            Re-analyze
          </Button>
        </div>
      </div>

      {analyze.error && (
        <div className="flex gap-2 rounded-md border border-amber-500/30 bg-amber-500/10 p-3 text-sm text-amber-800 dark:text-amber-200">
          <AlertTriangle className="mt-0.5 h-4 w-4 shrink-0" />
          <span>{analyze.error}</span>
        </div>
      )}

      {analyze.isPending && !report && (
        <div className="py-10 text-center text-sm text-muted-foreground">Reading load...</div>
      )}

      {report && isHealthy(report) && (
        <div className="flex items-center gap-2 rounded-md border border-emerald-500/30 bg-emerald-500/5 p-3 text-sm">
          <CheckCircle2 className="h-4 w-4 text-emerald-600 dark:text-emerald-400" />
          <span>Nothing to flag in this window.</span>
        </div>
      )}

      {report?.findings.map((finding) => (
        <FindingCard
          key={finding.code}
          finding={finding}
          supportedActions={supportedActions}
          onAction={onAction}
        />
      ))}

      {/*
        Shown last and quietly: these are gaps in the input, not findings. Left
        out entirely, a report missing the throttle split would read as a clean
        bill of health.
      */}
      {report && report.degraded.length > 0 && (
        <div className="rounded-md border border-dashed p-3 text-xs text-muted-foreground">
          <div className="mb-1 font-medium">Not measured</div>
          <ul className="list-inside list-disc space-y-1">
            {report.degraded.map((note) => (
              <li key={note}>{note}</li>
            ))}
          </ul>
        </div>
      )}
    </div>
  );
}
