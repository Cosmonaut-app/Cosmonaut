import { AlertTriangle, ArrowRight, CheckCircle2, Info } from "lucide-react";
import { useMemo } from "react";
import { useQueryStore } from "@/stores/queryStore";
import { IndexAdvisorPanel } from "./IndexAdvisorPanel";

type PlanStep = {
  label: string;
  detail: string;
  tone: "info" | "warn" | "good";
};

type Opportunity = {
  title: string;
  detail: string;
  severity: "low" | "medium" | "high";
};

function escapeRegExp(input: string): string {
  return input.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

function metricBar(percentage: number): string {
  const clamped = Math.max(0, Math.min(100, percentage));
  return `${clamped}%`;
}

export function ExplainPlanPanel() {
  const activeTab = useQueryStore((s) => s.tabs.find((t) => t.id === s.activeTabId));
  const result = activeTab?.result;

  const analysis = useMemo(() => {
    if (!activeTab || !result) {
      return { steps: [] as PlanStep[], opportunities: [] as Opportunity[] };
    }

    const sql = activeTab.query;
    const sqlUpper = sql.toUpperCase();
    const pkPath = activeTab.selectedPartitionKeyPath ?? activeTab.partitionKeyPaths[0] ?? "";
    const pkField = pkPath.split("/").filter(Boolean).pop() ?? "";
    const hasPkFieldReference = pkField
      ? new RegExp(`\\b${escapeRegExp(pkField)}\\b`, "i").test(sql)
      : false;

    const hasWhere = /\bWHERE\b/i.test(sqlUpper);
    const hasSelectStar = /\bSELECT\s+\*/i.test(sqlUpper);
    const hasOrderBy = /\bORDER\s+BY\b/i.test(sqlUpper);
    const hasJoin = /\bJOIN\b/i.test(sqlUpper);
    const hasAggregate = /\b(COUNT|SUM|AVG|MIN|MAX)\s*\(/i.test(sqlUpper);
    const hasLike = /\bLIKE\b/i.test(sqlUpper);
    const hasOffsetLimit = /\b(OFFSET|LIMIT)\b/i.test(sqlUpper);

    const steps: PlanStep[] = [
      activeTab.useCrossPartition
        ? {
            label: "Partition Fan-out",
            detail: "Query spans multiple logical partitions.",
            tone: "warn",
          }
        : {
            label: "Single Partition",
            detail: "Scoped by partition key to a focused lookup path.",
            tone: "good",
          },
      hasWhere
        ? {
            label: "Filter",
            detail: hasPkFieldReference
              ? "Filter likely uses partition-aligned predicates."
              : "Filter present, but partition alignment is unclear.",
            tone: hasPkFieldReference ? "good" : "info",
          }
        : {
            label: "Scan",
            detail: "No WHERE clause detected; likely broader scan.",
            tone: "warn",
          },
    ];

    if (hasOrderBy) {
      steps.push({
        label: "Sort",
        detail: "ORDER BY detected; verify supporting composite indexes.",
        tone: "info",
      });
    }
    if (hasAggregate) {
      steps.push({
        label: "Aggregate",
        detail: "Aggregate operation may require extra compute per partition.",
        tone: "info",
      });
    }
    steps.push({
      label: "Project",
      detail: hasSelectStar
        ? "SELECT * returns full documents."
        : "Projection appears narrowed to selected fields.",
      tone: hasSelectStar ? "warn" : "good",
    });

    const opportunities: Opportunity[] = [];
    if (activeTab.useCrossPartition) {
      opportunities.push({
        title: "Cross-partition fan-out",
        detail: "Specify partition key when possible to reduce partition hops and RU.",
        severity: "high",
      });
    }
    if (!hasWhere) {
      opportunities.push({
        title: "Missing selective filter",
        detail: "Add predicates to avoid broad scans and reduce RU on large containers.",
        severity: "high",
      });
    }
    if (hasSelectStar) {
      opportunities.push({
        title: "Wide projection",
        detail: "Project only needed properties (`SELECT c.id, ...`) to cut payload and RU.",
        severity: "medium",
      });
    }
    if (hasOrderBy && !hasPkFieldReference) {
      opportunities.push({
        title: "Sort may be expensive",
        detail: "ORDER BY without partition alignment can increase cross-partition cost.",
        severity: "medium",
      });
    }
    if (hasJoin || hasLike || hasOffsetLimit) {
      opportunities.push({
        title: "Potentially expensive operators",
        detail: "JOIN/LIKE/OFFSET/LIMIT patterns can increase RU in Cosmos DB.",
        severity: "medium",
      });
    }
    if (result.request_charge <= 5) {
      opportunities.push({
        title: "Healthy RU profile",
        detail: "This execution is low-cost; treat current query shape as a good baseline.",
        severity: "low",
      });
    }

    return { steps, opportunities };
  }, [activeTab, result]);

  const durationBar = metricBar(((result?.duration_ms ?? 0) / 2000) * 100);
  const ruBar = metricBar(((result?.request_charge ?? 0) / 100) * 100);
  const throughputBar = metricBar(((result?.ru_per_sec ?? 0) / 200) * 100);

  if (!activeTab || !result) return null;

  return (
    <div className="h-full overflow-auto bg-background px-4 py-3">
      <div className="mb-3 text-xs text-muted-foreground">
        Explain plan is inferred from query shape and runtime metrics.
      </div>

      <div className="grid gap-2 md:grid-cols-3">
        <div className="rounded-md border border-border bg-card p-3">
          <div className="text-[11px] uppercase tracking-wide text-muted-foreground">
            Request Units
          </div>
          <div className="mt-1 text-lg font-semibold">{result.request_charge.toFixed(2)} RU</div>
          <div className="mt-2 h-1.5 rounded bg-muted">
            <div className="h-full rounded bg-cosmic-cyan" style={{ width: ruBar }} />
          </div>
        </div>
        <div className="rounded-md border border-border bg-card p-3">
          <div className="text-[11px] uppercase tracking-wide text-muted-foreground">Latency</div>
          <div className="mt-1 text-lg font-semibold">{result.duration_ms}ms</div>
          <div className="mt-2 h-1.5 rounded bg-muted">
            <div className="h-full rounded bg-cosmic-violet" style={{ width: durationBar }} />
          </div>
        </div>
        <div className="rounded-md border border-border bg-card p-3">
          <div className="text-[11px] uppercase tracking-wide text-muted-foreground">
            Throughput
          </div>
          <div className="mt-1 text-lg font-semibold">{result.ru_per_sec.toFixed(2)} RU/s</div>
          <div className="mt-2 h-1.5 rounded bg-muted">
            <div className="h-full rounded bg-cosmic-teal" style={{ width: throughputBar }} />
          </div>
        </div>
      </div>

      <div className="mt-4 rounded-md border border-border bg-card p-3">
        <div className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
          Inferred Pipeline
        </div>
        <div className="flex flex-wrap items-center gap-2">
          {analysis.steps.map((step, idx) => (
            <div
              key={`${step.label}-${step.detail}-${step.tone}`}
              className="flex items-center gap-2"
            >
              <div className="min-w-[150px] rounded-md border border-border bg-card px-2 py-1.5">
                <div className="flex items-center gap-1.5 text-xs font-medium">
                  {step.tone === "warn" ? (
                    <AlertTriangle className="h-3.5 w-3.5 text-amber-500" />
                  ) : step.tone === "good" ? (
                    <CheckCircle2 className="h-3.5 w-3.5 text-cosmic-teal" />
                  ) : (
                    <Info className="h-3.5 w-3.5 text-cosmic-cyan" />
                  )}
                  {step.label}
                </div>
                <div className="mt-0.5 text-[11px] text-muted-foreground">{step.detail}</div>
              </div>
              {idx < analysis.steps.length - 1 && (
                <ArrowRight className="h-3.5 w-3.5 text-muted-foreground/60" />
              )}
            </div>
          ))}
        </div>
      </div>

      <div className="mt-4 rounded-md border border-border bg-card p-3">
        <div className="mb-2 text-xs font-medium uppercase tracking-wide text-muted-foreground">
          Optimization Notes
        </div>
        <div className="space-y-2">
          {analysis.opportunities.map((item) => (
            <div key={item.title} className="rounded-md border border-border bg-card px-2 py-1.5">
              <div className="flex items-center gap-2">
                <span
                  className={
                    item.severity === "high"
                      ? "rounded bg-destructive/20 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-destructive"
                      : item.severity === "medium"
                        ? "rounded bg-amber-500/20 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-amber-500"
                        : "rounded bg-cosmic-teal/20 px-1.5 py-0.5 text-[10px] font-semibold uppercase text-cosmic-teal"
                  }
                >
                  {item.severity}
                </span>
                <span className="text-xs font-medium">{item.title}</span>
              </div>
              <div className="mt-1 text-xs text-muted-foreground">{item.detail}</div>
            </div>
          ))}
        </div>
      </div>

      <IndexAdvisorPanel />
    </div>
  );
}
