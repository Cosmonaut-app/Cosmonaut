import {
  AlertCircle,
  BarChart3,
  Clock,
  FileSearch,
  Gauge,
  Hash,
  Lightbulb,
  Loader2,
  Lock,
  Sparkles,
  TableProperties,
  Zap,
} from "lucide-react";
import { Badge } from "@/components/ui/badge";
import { Tabs, TabsContent, TabsList, TabsTrigger } from "@/components/ui/tabs";
import { useQueryStore } from "@/stores/queryStore";
import { DocumentViewer } from "./DocumentViewer";
import { ExplainPlanPanel } from "./ExplainPlanPanel";
import { InsightsDashboardPanel } from "./InsightsDashboardPanel";
import { JsonViewer } from "./JsonViewer";
import { QueryStatsPanel } from "./QueryStatsPanel";
import { ResultsTable } from "./ResultsTable";

const TAB_TRIGGER =
  "text-xs h-7 px-3 gap-1.5 rounded-b-none rounded-t-md border border-transparent text-muted-foreground hover:text-foreground data-[state=active]:border-border data-[state=active]:border-b-transparent data-[state=active]:bg-card data-[state=active]:text-foreground data-[state=active]:shadow-none";

function StatChip({
  icon,
  value,
  label,
  tone,
}: {
  icon: React.ReactNode;
  value: string;
  label: string;
  tone: string;
}) {
  return (
    <span
      className="inline-flex items-center gap-1 rounded-md border border-border/40 bg-muted/30 px-1.5 py-0.5 font-mono tabular-nums"
      title={label}
    >
      <span className={tone}>{icon}</span>
      {value}
    </span>
  );
}

export function ResultsPanel() {
  const { tabs, activeTabId, updateTab } = useQueryStore();
  const activeTab = tabs.find((t) => t.id === activeTabId);

  if (!activeTab) return null;

  if (activeTab.isExecuting) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-3 bg-background/30">
        <div className="relative">
          <div className="absolute inset-0 rounded-full bg-cosmic-gradient opacity-30 blur-lg" />
          <Loader2 className="relative h-7 w-7 animate-spin text-cosmic-cyan" />
        </div>
        <div className="flex flex-col items-center gap-1">
          <span className="text-sm font-medium text-foreground">Executing query…</span>
          <span className="text-[11px] text-muted-foreground">
            Streaming results from Cosmos DB
          </span>
        </div>
      </div>
    );
  }

  if (activeTab.error) {
    return (
      <div className="flex h-full items-center justify-center p-6">
        <div className="flex max-w-lg items-start gap-3 rounded-lg border border-destructive/30 bg-destructive/5 p-4">
          <AlertCircle className="h-5 w-5 shrink-0 text-destructive" />
          <div className="min-w-0">
            <div className="text-sm font-semibold text-destructive">Query failed</div>
            <pre className="mt-1 max-h-64 overflow-auto whitespace-pre-wrap break-words text-xs text-destructive/90 font-mono">
              {activeTab.error}
            </pre>
          </div>
        </div>
      </div>
    );
  }

  if (!activeTab.result) {
    return (
      <div className="flex h-full flex-col items-center justify-center gap-3 text-muted-foreground">
        <div className="relative">
          <div className="absolute inset-0 rounded-full bg-cosmic-gradient opacity-15 blur-2xl" />
          <FileSearch className="relative h-10 w-10 opacity-40" />
        </div>
        <div className="flex flex-col items-center">
          <p className="text-sm font-medium">Run a query to see results</p>
          <p className="mt-1 text-[11px] opacity-70">
            <kbd className="rounded border border-border/60 bg-muted/30 px-1 py-px font-mono text-[10px]">
              ⌘↵
            </kbd>{" "}
            to execute
          </p>
        </div>
      </div>
    );
  }

  const encryptedPaths = activeTab.clientEncryptionPolicy?.included_paths ?? [];

  return (
    <div className="flex h-full flex-col">
      <Tabs
        value={activeTab.resultView}
        onValueChange={(v) =>
          updateTab(activeTab.id, {
            resultView: v as "table" | "json" | "document" | "explain" | "stats" | "insights",
          })
        }
        className="flex h-full flex-col"
      >
        <div className="flex items-center justify-between gap-3 border-b border-border/60 px-2 bg-card/30">
          <TabsList className="h-8 bg-transparent gap-0.5">
            <TabsTrigger value="table" className={TAB_TRIGGER}>
              <TableProperties className="h-3 w-3" />
              Table
            </TabsTrigger>
            <TabsTrigger value="json" className={TAB_TRIGGER}>
              {"{ }"} JSON
            </TabsTrigger>
            {activeTab.selectedDocumentIndex !== null && (
              <TabsTrigger value="document" className={TAB_TRIGGER}>
                Document
              </TabsTrigger>
            )}
            <TabsTrigger value="explain" className={TAB_TRIGGER}>
              <Lightbulb className="h-3 w-3" />
              Explain
            </TabsTrigger>
            <TabsTrigger value="stats" className={TAB_TRIGGER}>
              <Sparkles className="h-3 w-3" />
              Stats
            </TabsTrigger>
            <TabsTrigger value="insights" className={TAB_TRIGGER}>
              <BarChart3 className="h-3 w-3" />
              Insights
            </TabsTrigger>
          </TabsList>
          <div className="flex shrink-0 items-center gap-1.5 text-[11px] text-muted-foreground">
            <StatChip
              icon={<Hash className="h-2.5 w-2.5" />}
              value={String(activeTab.result.count)}
              label="rows"
              tone="text-cosmic-cyan"
            />
            <StatChip
              icon={<Zap className="h-2.5 w-2.5" />}
              value={`${activeTab.result.request_charge.toFixed(2)} RU`}
              label="request units"
              tone="text-cosmic-warning"
            />
            <StatChip
              icon={<Clock className="h-2.5 w-2.5" />}
              value={`${activeTab.result.duration_ms}ms`}
              label="duration"
              tone="text-cosmic-violet"
            />
            <StatChip
              icon={<Gauge className="h-2.5 w-2.5" />}
              value={`${activeTab.result.ru_per_sec.toFixed(1)} RU/s`}
              label="throughput"
              tone="text-cosmic-teal"
            />
          </div>
        </div>
        {encryptedPaths.length > 0 && (
          <div className="flex flex-wrap items-center gap-2 border-b border-amber-500/20 bg-gradient-to-r from-amber-500/10 to-transparent px-3 py-1.5 text-[11px]">
            <span className="inline-flex items-center gap-1 font-semibold text-amber-700 dark:text-amber-300">
              <Lock className="h-3 w-3" />
              Always Encrypted
            </span>
            <span className="opacity-60 text-muted-foreground">·</span>
            {encryptedPaths.slice(0, 4).map((path) => (
              <Badge
                key={path.path}
                variant="outline"
                className="h-5 border-amber-500/30 bg-background/70 font-mono text-[10px]"
                title={`${path.encryption_type} via ${path.client_encryption_key_id}`}
              >
                {path.path}
              </Badge>
            ))}
            {encryptedPaths.length > 4 && (
              <Badge
                variant="outline"
                className="h-5 border-amber-500/30 bg-background/70 text-[10px]"
              >
                +{encryptedPaths.length - 4} more
              </Badge>
            )}
            <span className="ml-auto text-muted-foreground">
              Open a document to reveal decrypted values.
            </span>
          </div>
        )}
        <TabsContent value="table" className="mt-0 flex-1 overflow-hidden">
          <ResultsTable />
        </TabsContent>
        <TabsContent value="json" className="mt-0 flex-1 overflow-hidden">
          <JsonViewer />
        </TabsContent>
        <TabsContent value="document" className="mt-0 flex-1 overflow-hidden">
          <DocumentViewer />
        </TabsContent>
        <TabsContent value="explain" className="mt-0 flex-1 overflow-hidden">
          <ExplainPlanPanel />
        </TabsContent>
        <TabsContent value="stats" className="mt-0 flex-1 overflow-hidden">
          <QueryStatsPanel />
        </TabsContent>
        <TabsContent value="insights" className="mt-0 flex-1 overflow-hidden">
          <InsightsDashboardPanel />
        </TabsContent>
      </Tabs>
    </div>
  );
}
