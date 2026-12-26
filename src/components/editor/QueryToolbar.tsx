import {
  Bookmark,
  ChevronDown,
  Clock3,
  FolderOpen,
  Loader2,
  Play,
  Sparkles,
  Star,
  Trash2,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { AiQueryPopover } from "@/components/editor/AiQueryPopover";
import { QueryOptionsPopover } from "@/components/editor/QueryOptionsPopover";
import { SaveQueryPopover } from "@/components/editor/SaveQueryPopover";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { Input } from "@/components/ui/input";
import { Popover, PopoverContent, PopoverTrigger } from "@/components/ui/popover";
import { formatError } from "@/lib/errors";
import { formatWhen } from "@/lib/format";
import { executionModeLabel, planQueryExecution } from "@/lib/queryExecution";
import {
  countAllQuery,
  countByFieldQuery,
  distinctValuesQuery,
  escapeSqlString,
  estimateRu,
  fieldPathToAccessor,
  fieldStatsQuery,
  historyFavoriteKey,
  missingFieldQuery,
  pkPathToField,
  recentCountQuery,
  recentDocumentsQuery,
  savedFavoriteKey,
} from "@/lib/queryHelpers";
import type { QueryTab } from "@/lib/types";
import { useQueryStore } from "@/stores/queryStore";

const TEMPLATES = [
  {
    name: "All Documents",
    query: "SELECT * FROM c",
  },
  {
    name: "Top 100 by _ts",
    query: "SELECT TOP 100 * FROM c ORDER BY c._ts DESC",
  },
  {
    name: "Projection",
    query: "SELECT c.id, c._ts FROM c",
  },
  {
    name: "Count Documents",
    query: countAllQuery(),
  },
];

export function QueryToolbar() {
  const {
    tabs,
    activeTabId,
    updateTab,
    executeQuery,
    loadSavedQueries,
    savedQueries,
    saveQuery,
    deleteSavedQuery,
    queryHistory,
    favoriteQueryKeys,
    toggleFavoriteQuery,
    clearQueryHistory,
  } = useQueryStore();
  const [saveScope, setSaveScope] = useState<"collection" | "connection">("collection");
  const [saveName, setSaveName] = useState("");
  const [isSaveOpen, setIsSaveOpen] = useState(false);
  const [findByIdValue, setFindByIdValue] = useState("");
  const [latestCount, setLatestCount] = useState("50");
  const [fieldPath, setFieldPath] = useState("");
  const [recentDays, setRecentDays] = useState("7");
  const activeTab = tabs.find((t) => t.id === activeTabId);

  useEffect(() => {
    if (activeTab) {
      loadSavedQueries(activeTab.connectionId).catch((err) => {
        toast.error(`Failed to load saved queries: ${formatError(err)}`);
      });
    }
  }, [activeTab?.connectionId, loadSavedQueries, activeTab]);

  const favoriteKeySet = useMemo(() => new Set(favoriteQueryKeys), [favoriteQueryKeys]);

  const { collectionQueries, connectionQueries, favoriteSavedQueries, recentHistory } =
    useMemo(() => {
      if (!activeTab) {
        return {
          collectionQueries: [],
          connectionQueries: [],
          favoriteSavedQueries: [],
          recentHistory: [],
        };
      }
      const scopedSaved = savedQueries.filter((q) => q.connection_id === activeTab.connectionId);
      const collection = scopedSaved.filter(
        (q) => q.database === activeTab.database && q.container === activeTab.container,
      );
      const connection = scopedSaved.filter((q) => !q.database && !q.container);
      const favoriteSaved = scopedSaved.filter((q) => favoriteKeySet.has(savedFavoriteKey(q.id)));
      const history = queryHistory
        .filter((h) => h.connectionId === activeTab.connectionId)
        .slice(0, 8);
      return {
        collectionQueries: collection,
        connectionQueries: connection,
        favoriteSavedQueries: favoriteSaved,
        recentHistory: history,
      };
    }, [activeTab, savedQueries, queryHistory, favoriteKeySet]);

  if (!activeTab) return null;

  const ruEstimate = estimateRu(activeTab.query, activeTab.useCrossPartition, activeTab.maxItems);

  const handleExecute = async () => {
    if (!activeTab.query.trim()) {
      toast.error("Query is empty. Enter a SQL query before executing.");
      return;
    }
    if (!activeTab.useCrossPartition && !activeTab.partitionKeyValue.trim()) {
      toast.error("Partition key value is required, or enable cross-partition.");
      return;
    }
    try {
      await executeQuery(activeTab.id);
    } catch (err) {
      toast.error(`Query failed: ${formatError(err)}`);
    }
  };

  const handleSaveQuery = async () => {
    const fallbackName = activeTab.query.trim().split("\n")[0]?.slice(0, 48) || "New Query";
    const name = (saveName || fallbackName).trim();
    if (!name) return;
    try {
      await saveQuery(activeTab.id, saveScope, name);
      setSaveName("");
      setIsSaveOpen(false);
      toast.success(
        saveScope === "collection" ? "Saved to this collection" : "Saved to this connection",
      );
    } catch (err) {
      toast.error(`Failed to save query: ${formatError(err)}`);
    }
  };

  const handleDeleteSavedQuery = async (queryId: string, e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    try {
      await deleteSavedQuery(queryId);
      toast.success("Query deleted");
    } catch (err) {
      toast.error(`Failed to delete query: ${formatError(err)}`);
    }
  };

  const handleToggleFavoriteSaved = (queryId: string, e: React.MouseEvent) => {
    e.preventDefault();
    e.stopPropagation();
    toggleFavoriteQuery(savedFavoriteKey(queryId));
  };

  const handleToggleFavoriteHistory = (
    connectionId: string,
    database: string,
    container: string,
    query: string,
    e: React.MouseEvent,
  ) => {
    e.preventDefault();
    e.stopPropagation();
    toggleFavoriteQuery(historyFavoriteKey(connectionId, database, container, query));
  };

  const applyAiQuery = (updates: Partial<QueryTab>) => {
    updateTab(activeTab.id, updates);
  };

  // Reads the tab back from the store after the update; the `activeTab` this
  // render closed over still holds the previous query.
  const applyAiQueryAndRun = async (updates: Partial<QueryTab>) => {
    updateTab(activeTab.id, updates);
    try {
      await executeQuery(activeTab.id);
    } catch (err) {
      toast.error(`Query failed: ${formatError(err)}`);
    }
  };

  const applyTemplate = (query: string) => {
    updateTab(activeTab.id, { query });
  };

  const applyFindById = () => {
    const id = findByIdValue.trim();
    if (!id) {
      toast.error("Provide an id value.");
      return;
    }
    updateTab(activeTab.id, {
      query: `SELECT * FROM c WHERE c.id = '${escapeSqlString(id)}'`,
      useCrossPartition: false,
      maxItems: 1,
    });
  };

  const applyLatestDocuments = () => {
    const n = Number(latestCount);
    if (!Number.isFinite(n) || n <= 0) {
      toast.error("Latest N must be a positive number.");
      return;
    }
    const top = Math.min(5000, Math.floor(n));
    updateTab(activeTab.id, {
      query: `SELECT TOP ${top} * FROM c ORDER BY c._ts DESC`,
      useCrossPartition: true,
      maxItems: top,
    });
  };

  /**
   * Runs a builder against the field input.
   *
   * Every field-driven query shares the same failure mode — a name that is not a
   * safe identifier — so the check lives here rather than in four places.
   */
  const applyFieldQuery = (build: (accessor: string) => string, maxItems: number) => {
    const accessor = fieldPathToAccessor(fieldPath);
    if (!accessor) {
      toast.error("Provide a field name such as status or address.city.");
      return;
    }
    updateTab(activeTab.id, { query: build(accessor), useCrossPartition: true, maxItems });
  };

  const applyCountAll = () => {
    updateTab(activeTab.id, {
      query: countAllQuery(),
      useCrossPartition: true,
      // A count comes back as one row, so a large page size would only reserve
      // memory the query cannot use.
      maxItems: 1,
    });
  };

  const applyRecent = (countOnly: boolean) => {
    const days = Number(recentDays);
    if (!Number.isFinite(days) || days <= 0) {
      toast.error("Days must be a positive number.");
      return;
    }
    updateTab(activeTab.id, {
      query: countOnly ? recentCountQuery(days) : recentDocumentsQuery(days),
      useCrossPartition: true,
      maxItems: countOnly ? 1 : 100,
    });
  };

  const applyGroupByPartitionKey = () => {
    const pkPath = activeTab.selectedPartitionKeyPath ?? activeTab.partitionKeyPaths[0] ?? "/id";
    const field = pkPathToField(pkPath);
    updateTab(activeTab.id, {
      query: `SELECT ${field} AS partitionKey, COUNT(1) AS count FROM c GROUP BY ${field}`,
      useCrossPartition: true,
      maxItems: 500,
    });
  };

  // How the query will actually run, so an aggregate that fans out across every
  // partition is not indistinguishable from a cheap filter.
  const executionPlan = planQueryExecution(activeTab.query, activeTab.useCrossPartition);
  const executionTone =
    executionPlan.mode === "unsupported"
      ? "border-destructive/30 bg-destructive/5 text-destructive"
      : executionPlan.mode === "merged"
        ? "border-amber-500/30 bg-amber-500/10 text-amber-700 dark:text-amber-300"
        : "border-border bg-muted/40 text-muted-foreground";

  const ruTone =
    ruEstimate.high <= 10
      ? "text-cosmic-success border-cosmic-success/30 bg-cosmic-success/10"
      : ruEstimate.high <= 30
        ? "text-cosmic-warning border-cosmic-warning/30 bg-cosmic-warning/10"
        : "text-destructive border-destructive/30 bg-destructive/10";

  return (
    <div className="flex items-center gap-1.5 border-b border-border/60 bg-background/80 px-2 py-1.5 backdrop-blur-sm">
      <button
        type="button"
        className="group relative inline-flex h-7 items-center gap-1.5 rounded-md bg-primary px-3 text-xs font-semibold text-primary-foreground hover:brightness-110 active:brightness-95 disabled:opacity-50 disabled:pointer-events-none"
        onClick={handleExecute}
        disabled={activeTab.isExecuting}
        title={`Estimated ${ruEstimate.low}-${ruEstimate.high} RU`}
      >
        {activeTab.isExecuting ? (
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
        ) : (
          <Play className="h-3.5 w-3.5 fill-current" />
        )}
        <span className="hidden sm:inline">Run</span>
        <kbd className="hidden md:inline-flex ml-1 h-4 items-center rounded bg-black/15 px-1 font-mono text-[10px] tracking-tight">
          ⌘↵
        </kbd>
      </button>

      <div
        className={`flex items-center gap-1 rounded-md border px-1.5 py-0.5 text-[10px] font-mono tabular-nums ${ruTone}`}
        title="Heuristic RU estimate"
      >
        <span className="opacity-60">~</span>
        {ruEstimate.low}–{ruEstimate.high}
        <span className="opacity-60">RU</span>
      </div>

      <div
        className={`hidden items-center rounded-md border px-1.5 py-0.5 text-[10px] sm:flex ${executionTone}`}
        title={executionPlan.detail}
      >
        {executionModeLabel(executionPlan.mode)}
      </div>

      <div className="h-4 w-px bg-border/60 mx-1" />

      <DropdownMenu>
        <DropdownMenuTrigger asChild>
          <Button size="sm" variant="ghost" className="h-7 gap-1.5 text-xs">
            <FolderOpen className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Open</span>
            <ChevronDown className="h-3 w-3 opacity-50" />
          </Button>
        </DropdownMenuTrigger>
        <DropdownMenuContent align="start" className="w-80">
          {favoriteSavedQueries.length > 0 && (
            <>
              <DropdownMenuLabel className="flex items-center gap-2 text-xs">
                <Star className="h-3 w-3 text-amber-500" />
                Favorites
              </DropdownMenuLabel>
              {favoriteSavedQueries.map((q) => (
                <DropdownMenuItem
                  key={`fav-${q.id}`}
                  className="group flex items-center justify-between gap-2 py-1 cursor-pointer"
                  onSelect={() => updateTab(activeTab.id, { query: q.query })}
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-medium">{q.name}</div>
                    <div className="truncate text-[10px] text-muted-foreground font-mono">
                      {q.query}
                    </div>
                  </div>
                  <button
                    type="button"
                    className="h-5 w-5 rounded hover:bg-accent flex items-center justify-center text-amber-500"
                    onClick={(e) => handleToggleFavoriteSaved(q.id, e)}
                    title="Unfavorite"
                  >
                    <Star className="h-3 w-3 fill-current" />
                  </button>
                </DropdownMenuItem>
              ))}
              <DropdownMenuSeparator />
            </>
          )}

          <DropdownMenuLabel className="flex items-center gap-2 text-xs">
            <Bookmark className="h-3 w-3 text-cosmic-cyan" />
            Collection Queries
          </DropdownMenuLabel>
          {collectionQueries.length === 0 ? (
            <div className="px-2 py-2 text-xs text-muted-foreground">
              No saved queries for this collection
            </div>
          ) : (
            collectionQueries.map((q) => (
              <DropdownMenuItem
                key={q.id}
                className="group flex items-center justify-between gap-2 py-1 cursor-pointer"
                onSelect={() => updateTab(activeTab.id, { query: q.query })}
              >
                <div className="flex flex-col min-w-0 flex-1">
                  <span className="truncate font-medium">{q.name}</span>
                  <span className="truncate text-[10px] text-muted-foreground font-mono">
                    {q.query.slice(0, 60)}...
                  </span>
                </div>
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    className="h-5 w-5 rounded hover:bg-accent flex items-center justify-center text-amber-500"
                    onClick={(e) => handleToggleFavoriteSaved(q.id, e)}
                    title="Favorite"
                  >
                    <Star
                      className={`h-3 w-3 ${favoriteKeySet.has(savedFavoriteKey(q.id)) ? "fill-current" : ""}`}
                    />
                  </button>
                  <button
                    type="button"
                    className="opacity-0 group-hover:opacity-100 h-5 w-5 rounded hover:bg-destructive/20 flex items-center justify-center text-destructive transition-opacity"
                    onClick={(e) => handleDeleteSavedQuery(q.id, e)}
                    title="Delete query"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </div>
              </DropdownMenuItem>
            ))
          )}
          <DropdownMenuSeparator />

          <DropdownMenuLabel className="flex items-center gap-2 text-xs">
            <Bookmark className="h-3 w-3 text-cosmic-success" />
            Connection Queries
          </DropdownMenuLabel>
          {connectionQueries.length === 0 ? (
            <div className="px-2 py-2 text-xs text-muted-foreground">
              No connection-wide queries
            </div>
          ) : (
            connectionQueries.map((q) => (
              <DropdownMenuItem
                key={q.id}
                className="group flex items-center justify-between gap-2 py-1 cursor-pointer"
                onSelect={() => updateTab(activeTab.id, { query: q.query })}
              >
                <div className="flex flex-col min-w-0 flex-1">
                  <span className="truncate font-medium">{q.name}</span>
                  <span className="truncate text-[10px] text-muted-foreground font-mono">
                    {q.query.slice(0, 60)}...
                  </span>
                </div>
                <div className="flex items-center gap-1">
                  <button
                    type="button"
                    className="h-5 w-5 rounded hover:bg-accent flex items-center justify-center text-amber-500"
                    onClick={(e) => handleToggleFavoriteSaved(q.id, e)}
                    title="Favorite"
                  >
                    <Star
                      className={`h-3 w-3 ${favoriteKeySet.has(savedFavoriteKey(q.id)) ? "fill-current" : ""}`}
                    />
                  </button>
                  <button
                    type="button"
                    className="opacity-0 group-hover:opacity-100 h-5 w-5 rounded hover:bg-destructive/20 flex items-center justify-center text-destructive transition-opacity"
                    onClick={(e) => handleDeleteSavedQuery(q.id, e)}
                    title="Delete query"
                  >
                    <Trash2 className="h-3 w-3" />
                  </button>
                </div>
              </DropdownMenuItem>
            ))
          )}
          <DropdownMenuSeparator />

          <DropdownMenuLabel className="flex items-center justify-between gap-2 text-xs">
            <span className="flex items-center gap-2">
              <Clock3 className="h-3 w-3 text-cosmic-violet" />
              Query History
            </span>
            <button
              type="button"
              className="text-[10px] text-muted-foreground hover:text-foreground"
              onClick={(e) => {
                e.preventDefault();
                e.stopPropagation();
                clearQueryHistory();
              }}
            >
              Clear
            </button>
          </DropdownMenuLabel>
          {recentHistory.length === 0 ? (
            <div className="px-2 py-2 text-xs text-muted-foreground">No recent executions</div>
          ) : (
            recentHistory.map((h) => {
              const key = historyFavoriteKey(h.connectionId, h.database, h.container, h.query);
              return (
                <DropdownMenuItem
                  key={h.id}
                  className="group flex items-center justify-between gap-2 py-1 cursor-pointer"
                  onSelect={() => updateTab(activeTab.id, { query: h.query })}
                >
                  <div className="min-w-0 flex-1">
                    <div className="truncate font-medium">
                      {h.database}/{h.container}
                    </div>
                    <div className="truncate text-[10px] text-muted-foreground font-mono">
                      {h.query}
                    </div>
                    <div className="text-[10px] text-muted-foreground">
                      {formatWhen(h.executedAt)}
                      {h.requestCharge !== undefined && ` • ${h.requestCharge.toFixed(2)} RU`}
                    </div>
                  </div>
                  <button
                    type="button"
                    className="h-5 w-5 rounded hover:bg-accent flex items-center justify-center text-amber-500"
                    onClick={(e) =>
                      handleToggleFavoriteHistory(
                        h.connectionId,
                        h.database,
                        h.container,
                        h.query,
                        e,
                      )
                    }
                    title="Favorite"
                  >
                    <Star className={`h-3 w-3 ${favoriteKeySet.has(key) ? "fill-current" : ""}`} />
                  </button>
                </DropdownMenuItem>
              );
            })
          )}
        </DropdownMenuContent>
      </DropdownMenu>

      <SaveQueryPopover
        open={isSaveOpen}
        onOpenChange={setIsSaveOpen}
        name={saveName}
        onNameChange={setSaveName}
        scope={saveScope}
        onScopeChange={setSaveScope}
        onSave={handleSaveQuery}
      />

      <Popover>
        <PopoverTrigger asChild>
          <Button size="sm" variant="ghost" className="h-7 gap-1.5 text-xs">
            <Sparkles className="h-3.5 w-3.5" />
            <span className="hidden sm:inline">Smart</span>
          </Button>
        </PopoverTrigger>
        <PopoverContent className="w-96 p-3" align="start">
          <div className="space-y-4">
            <div className="text-sm font-medium">Smart Querying</div>

            <div className="space-y-2">
              <div className="text-xs font-medium text-muted-foreground">Templates</div>
              <div className="grid grid-cols-1 gap-1">
                {TEMPLATES.map((template) => (
                  <Button
                    key={template.name}
                    variant="bezel"
                    size="sm"
                    className="justify-start"
                    onClick={() => applyTemplate(template.query)}
                  >
                    {template.name}
                  </Button>
                ))}
              </div>
            </div>

            <div className="space-y-2">
              <div className="text-xs font-medium text-muted-foreground">Find by id</div>
              <div className="flex gap-2">
                <Input
                  className="h-8 text-sm font-mono"
                  value={findByIdValue}
                  onChange={(e) => setFindByIdValue(e.target.value)}
                  placeholder="document id"
                />
                <Button size="sm" className="h-8" onClick={applyFindById}>
                  Apply
                </Button>
              </div>
            </div>

            <div className="space-y-2">
              <div className="text-xs font-medium text-muted-foreground">Latest N documents</div>
              <div className="flex gap-2">
                <Input
                  className="h-8 w-24 text-sm font-mono"
                  value={latestCount}
                  onChange={(e) => setLatestCount(e.target.value)}
                  placeholder="50"
                />
                <Button size="sm" className="h-8" onClick={applyLatestDocuments}>
                  Apply
                </Button>
              </div>
            </div>

            <div className="space-y-2">
              <div className="text-xs font-medium text-muted-foreground">Counts</div>
              <div className="flex flex-wrap gap-2">
                <Button size="sm" className="h-8" onClick={applyCountAll}>
                  Count all documents
                </Button>
                <Button
                  size="sm"
                  variant="bezel"
                  className="h-8"
                  onClick={applyGroupByPartitionKey}
                >
                  Count by partition key
                </Button>
              </div>
            </div>

            <div className="space-y-2">
              <div className="text-xs font-medium text-muted-foreground">By field</div>
              <Input
                className="h-8 text-sm font-mono"
                value={fieldPath}
                onChange={(e) => setFieldPath(e.target.value)}
                placeholder="status or address.city"
                aria-label="Field path"
              />
              <div className="flex flex-wrap gap-2">
                <Button
                  size="sm"
                  variant="bezel"
                  className="h-8"
                  onClick={() => applyFieldQuery(countByFieldQuery, 500)}
                >
                  Count by field
                </Button>
                <Button
                  size="sm"
                  variant="bezel"
                  className="h-8"
                  onClick={() => applyFieldQuery(distinctValuesQuery, 500)}
                >
                  Distinct values
                </Button>
                <Button
                  size="sm"
                  variant="bezel"
                  className="h-8"
                  onClick={() => applyFieldQuery(fieldStatsQuery, 1)}
                >
                  Min / max / avg
                </Button>
                <Button
                  size="sm"
                  variant="bezel"
                  className="h-8"
                  onClick={() => applyFieldQuery(missingFieldQuery, 100)}
                >
                  Missing field
                </Button>
              </div>
            </div>

            <div className="space-y-2">
              <div className="text-xs font-medium text-muted-foreground">Recent activity</div>
              <div className="flex gap-2">
                <Input
                  className="h-8 w-20 text-sm font-mono"
                  value={recentDays}
                  onChange={(e) => setRecentDays(e.target.value)}
                  placeholder="7"
                  aria-label="Days"
                />
                <Button
                  size="sm"
                  variant="bezel"
                  className="h-8"
                  onClick={() => applyRecent(false)}
                >
                  Last N days
                </Button>
                <Button size="sm" variant="bezel" className="h-8" onClick={() => applyRecent(true)}>
                  Count last N days
                </Button>
              </div>
            </div>
          </div>
        </PopoverContent>
      </Popover>

      <AiQueryPopover tab={activeTab} onApply={applyAiQuery} onApplyAndRun={applyAiQueryAndRun} />

      <div className="flex-1" />

      <QueryOptionsPopover
        tab={activeTab}
        onChange={(updates) => updateTab(activeTab.id, updates)}
      />

      <div className="hidden xl:flex items-center gap-1.5 ml-2 pl-2 border-l border-border">
        <span className="text-[10px] text-muted-foreground font-mono">
          {activeTab.partitionKeyPaths[0] || "PK"}:
        </span>
        <Input
          className="h-6 w-28 text-xs font-mono bg-muted/50"
          placeholder={activeTab.useCrossPartition ? "×" : "value"}
          value={activeTab.partitionKeyValue}
          onChange={(e) => updateTab(activeTab.id, { partitionKeyValue: e.target.value })}
          disabled={activeTab.useCrossPartition}
        />
        <label className="flex items-center gap-1 text-[10px] text-muted-foreground cursor-pointer">
          <input
            type="checkbox"
            className="h-3 w-3"
            checked={activeTab.useCrossPartition}
            onChange={(e) => updateTab(activeTab.id, { useCrossPartition: e.target.checked })}
          />
          ×PK
        </label>
      </div>
    </div>
  );
}
