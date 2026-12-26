import {
  Bookmark,
  ChevronDown,
  ChevronRight,
  Code2,
  Database,
  FolderTree,
  Pencil,
  Plus,
  RefreshCw,
  Trash2,
} from "lucide-react";
import { useEffect, useMemo, useState } from "react";
import { toast } from "sonner";
import { CreateResourceDialog } from "@/components/dialogs/CreateResourceDialog";
import { DatabaseTree } from "@/components/explorer/DatabaseTree";
import { SavedQueryActionDialog } from "@/components/layout/SavedQueryActionDialog";
import { Button } from "@/components/ui/button";
import { ScrollArea } from "@/components/ui/scroll-area";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import { formatError } from "@/lib/errors";
import { useConnectionStore } from "@/stores/connectionStore";
import { useExplorerStore } from "@/stores/explorerStore";
import { useQueryStore } from "@/stores/queryStore";

type PendingAction =
  | { type: "delete"; query: { id: string; name: string } }
  | {
      type: "rename";
      query: {
        id: string;
        name: string;
        query: string;
        connection_id: string;
        database?: string | null;
        container?: string | null;
      };
    }
  | null;

export function Sidebar() {
  const { connections, activeConnectionId, loadConnections, setShowManager, setActiveConnection } =
    useConnectionStore();
  const { loadDatabases, refresh, databases } = useExplorerStore();
  const {
    tabs,
    activeTabId,
    setActiveTab,
    updateTab,
    openTab,
    savedQueries,
    loadSavedQueries,
    updateSavedQuery,
    deleteSavedQuery,
  } = useQueryStore();
  const [pendingAction, setPendingAction] = useState<PendingAction>(null);
  const [renameValue, setRenameValue] = useState("");
  const [isExplorerOpen, setIsExplorerOpen] = useState(true);
  const [isSavedQueriesOpen, setIsSavedQueriesOpen] = useState(true);
  const [showCreateDatabase, setShowCreateDatabase] = useState(false);
  const activeTab = tabs.find((t) => t.id === activeTabId);

  const loadSavedAction = useAsyncAction((connectionId: string) => loadSavedQueries(connectionId), {
    errorMessage: "Failed to load saved queries",
  });

  useEffect(() => {
    loadConnections();
  }, [loadConnections]);

  useEffect(() => {
    if (!activeConnectionId) return;
    void loadSavedAction.run(activeConnectionId);
  }, [activeConnectionId, loadSavedAction.run]);

  const savedForConnection = useMemo(() => {
    if (!activeConnectionId) return [];
    return savedQueries.filter((q) => q.connection_id === activeConnectionId);
  }, [activeConnectionId, savedQueries]);

  const collectionQueries = savedForConnection.filter((q) => q.database && q.container);
  const connectionQueries = savedForConnection.filter((q) => !q.database && !q.container);

  const handleConnect = async (connectionId: string) => {
    setActiveConnection(connectionId);
    try {
      await loadDatabases(connectionId);
    } catch (err) {
      toast.error(`Failed to load databases: ${formatError(err)}`);
    }
  };

  const handleRefresh = async () => {
    if (activeConnectionId) {
      try {
        await refresh(activeConnectionId);
        toast.success("Refreshed");
      } catch (err) {
        toast.error(`Failed to refresh: ${formatError(err)}`);
      }
    }
  };

  const resolvePartitionKeyPaths = async (
    connectionId: string,
    database: string,
    container: string,
  ) => {
    const dbNodes = databases[connectionId] || [];
    const dbNode = dbNodes.find((n) => n.info.id === database);
    const containerInfo = dbNode?.containers.find((c) => c.id === container);
    if (containerInfo) {
      return {
        partitionKeyPaths: containerInfo.partition_key_paths,
        clientEncryptionPolicy: containerInfo.client_encryption_policy,
      };
    }
    const containers = await commands.listContainers(connectionId, database);
    const resolvedContainer = containers.find((c) => c.id === container);
    return {
      partitionKeyPaths: resolvedContainer?.partition_key_paths ?? [],
      clientEncryptionPolicy: resolvedContainer?.client_encryption_policy,
    };
  };

  const applySavedQuery = async (query: (typeof savedForConnection)[number]) => {
    if (query.database && query.container) {
      const existingTab = tabs.find(
        (t) =>
          t.connectionId === query.connection_id &&
          t.database === query.database &&
          t.container === query.container,
      );
      if (existingTab) {
        setActiveTab(existingTab.id);
        updateTab(existingTab.id, { query: query.query });
        return;
      }

      try {
        const { partitionKeyPaths, clientEncryptionPolicy } = await resolvePartitionKeyPaths(
          query.connection_id,
          query.database,
          query.container,
        );
        openTab({
          connectionId: query.connection_id,
          database: query.database,
          container: query.container,
          partitionKeyPaths,
          clientEncryptionPolicy,
          initialQuery: query.query,
        });
      } catch (err) {
        toast.error(`Failed to open container: ${formatError(err)}`);
      }
      return;
    }

    if (!activeTab || activeTab.connectionId !== query.connection_id) {
      toast.error("Open a container tab to apply a connection query.");
      return;
    }
    updateTab(activeTab.id, { query: query.query });
  };

  const handleRenameQuery = (query: (typeof savedForConnection)[number]) => {
    setRenameValue(query.name);
    setPendingAction({ type: "rename", query });
  };

  const handleDeleteQuery = (query: (typeof savedForConnection)[number]) => {
    setPendingAction({ type: "delete", query });
  };

  const confirmAction = async () => {
    if (!pendingAction) return;

    try {
      if (pendingAction.type === "delete") {
        await deleteSavedQuery(pendingAction.query.id);
        toast.success("Query deleted");
      } else if (pendingAction.type === "rename") {
        const name = renameValue.trim();
        if (!name) {
          toast.error("Name cannot be empty");
          return;
        }
        await updateSavedQuery({
          id: pendingAction.query.id,
          name,
          query: pendingAction.query.query,
          connection_id: pendingAction.query.connection_id,
          database: pendingAction.query.database ?? undefined,
          container: pendingAction.query.container ?? undefined,
        });
        toast.success("Query renamed");
      }
    } catch (err) {
      toast.error(`Action failed: ${formatError(err)}`);
    }
    setPendingAction(null);
    setRenameValue("");
  };

  const cancelAction = () => {
    setPendingAction(null);
    setRenameValue("");
  };

  return (
    <TooltipProvider delayDuration={300}>
      <div className="flex h-full flex-col bg-sidebar text-sidebar-foreground">
        {/* Explorer Section Header */}
        <div className="flex items-center justify-between border-b border-border/40 px-2 py-1.5 hover:bg-accent/20">
          <button
            type="button"
            className="group flex min-w-0 flex-1 items-center gap-1.5 text-left"
            onClick={() => setIsExplorerOpen(!isExplorerOpen)}
          >
            {isExplorerOpen ? (
              <ChevronDown className="h-3 w-3 text-muted-foreground transition-transform" />
            ) : (
              <ChevronRight className="h-3 w-3 text-muted-foreground transition-transform" />
            )}
            <FolderTree className="h-3.5 w-3.5 text-primary" />
            <span className="text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground group-hover:text-foreground">
              Explorer
            </span>
          </button>
          <div className="flex items-center gap-0.5">
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-5 w-5 rounded text-muted-foreground hover:text-primary"
                  onClick={handleRefresh}
                  disabled={!activeConnectionId}
                >
                  <RefreshCw className="h-2.5 w-2.5" />
                </Button>
              </TooltipTrigger>
              <TooltipContent side="bottom" className="text-xs">
                Refresh databases
              </TooltipContent>
            </Tooltip>
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-5 w-5 rounded text-muted-foreground hover:text-primary"
                  onClick={() => setShowCreateDatabase(true)}
                  disabled={!activeConnectionId}
                >
                  <Database className="h-2.5 w-2.5" />
                </Button>
              </TooltipTrigger>
              <TooltipContent side="bottom" className="text-xs">
                New database
              </TooltipContent>
            </Tooltip>
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-5 w-5 rounded text-muted-foreground hover:text-primary"
                  onClick={() => setShowManager(true)}
                >
                  <Plus className="h-2.5 w-2.5" />
                </Button>
              </TooltipTrigger>
              <TooltipContent side="bottom" className="text-xs">
                Manage connections
              </TooltipContent>
            </Tooltip>
          </div>
        </div>

        {/* Explorer Content */}
        {isExplorerOpen && (
          <ScrollArea className="flex-1 min-h-0">
            <div className="py-1">
              {connections.length === 0 ? (
                <div className="mx-2 my-3 flex flex-col items-center gap-2 rounded-md border border-dashed border-border/60 px-3 py-5 text-center">
                  <div className="grid h-8 w-8 place-items-center rounded-full bg-muted/40">
                    <FolderTree className="h-3.5 w-3.5 text-muted-foreground" />
                  </div>
                  <p className="text-[11px] font-medium text-foreground">No connections yet</p>
                  <p className="text-[10px] leading-relaxed text-muted-foreground">
                    Connect to a Cosmos account to browse databases and containers.
                  </p>
                  <Button
                    variant="bezel"
                    size="sm"
                    className="h-6 text-[10px] px-2"
                    onClick={() => setShowManager(true)}
                  >
                    <Plus className="mr-1 h-2.5 w-2.5" />
                    Add connection
                  </Button>
                </div>
              ) : (
                connections.map((conn) => (
                  <DatabaseTree
                    key={conn.id}
                    connection={conn}
                    isActive={conn.id === activeConnectionId}
                    onConnect={() => handleConnect(conn.id)}
                  />
                ))
              )}
            </div>
          </ScrollArea>
        )}

        {/* Saved Queries Section Header */}
        <div className="flex items-center justify-between border-y border-border/40 px-2 py-1.5 hover:bg-accent/20">
          <button
            type="button"
            className="group flex min-w-0 flex-1 items-center gap-1.5 text-left"
            onClick={() => setIsSavedQueriesOpen(!isSavedQueriesOpen)}
          >
            {isSavedQueriesOpen ? (
              <ChevronDown className="h-3 w-3 text-muted-foreground transition-transform" />
            ) : (
              <ChevronRight className="h-3 w-3 text-muted-foreground transition-transform" />
            )}
            <Code2 className="h-3.5 w-3.5 text-primary" />
            <span className="text-[10px] font-semibold uppercase tracking-[0.08em] text-muted-foreground group-hover:text-foreground">
              Saved Queries
            </span>
            {savedForConnection.length > 0 && (
              <span className="ml-0.5 rounded bg-primary/15 px-1.5 text-[9px] font-semibold tabular-nums text-primary">
                {savedForConnection.length}
              </span>
            )}
          </button>
          <div className="flex items-center">
            <Tooltip>
              <TooltipTrigger asChild>
                <Button
                  variant="ghost"
                  size="icon"
                  className="h-5 w-5 rounded text-muted-foreground hover:text-primary"
                  onClick={() => activeConnectionId && loadSavedQueries(activeConnectionId)}
                  disabled={!activeConnectionId || loadSavedAction.isPending}
                >
                  <RefreshCw
                    className={`h-2.5 w-2.5 ${loadSavedAction.isPending ? "animate-spin" : ""}`}
                  />
                </Button>
              </TooltipTrigger>
              <TooltipContent side="bottom" className="text-xs">
                Reload
              </TooltipContent>
            </Tooltip>
          </div>
        </div>

        {/* Saved Queries Content */}
        {isSavedQueriesOpen && (
          <ScrollArea className="flex-1 min-h-0">
            <div className="py-0.5">
              {!activeConnectionId ? (
                <div className="mx-2 my-2 rounded-md border border-dashed border-border/50 px-3 py-3 text-[10px] text-muted-foreground text-center">
                  Connect to view saved queries
                </div>
              ) : savedForConnection.length === 0 ? (
                <div className="mx-2 my-2 rounded-md border border-dashed border-border/50 px-3 py-3 text-center">
                  <p className="text-[10px] font-medium text-foreground">No saved queries</p>
                  <p className="mt-0.5 text-[10px] text-muted-foreground">
                    Save a query from the editor toolbar to reuse it later.
                  </p>
                </div>
              ) : (
                <>
                  {/* Collection Queries */}
                  {collectionQueries.length > 0 && (
                    <div className="mb-1">
                      <div className="px-2 py-0.5 text-[9px] uppercase tracking-wider text-muted-foreground/60 font-medium">
                        Collection
                      </div>
                      {collectionQueries.map((query) => (
                        <Tooltip key={query.id}>
                          <TooltipTrigger asChild>
                            <div className="group mx-0.5 flex items-center gap-1.5 rounded px-1.5 py-1 hover:bg-accent/30">
                              <Bookmark className="h-2.5 w-2.5 shrink-0 text-primary" />
                              <button
                                type="button"
                                className="min-w-0 flex-1 text-left"
                                onClick={() => applySavedQuery(query)}
                              >
                                <div className="truncate text-[11px]">{query.name}</div>
                              </button>
                              <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100">
                                <button
                                  type="button"
                                  className="p-0.5 rounded hover:bg-accent"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    handleRenameQuery(query);
                                  }}
                                >
                                  <Pencil className="h-2.5 w-2.5" />
                                </button>
                                <button
                                  type="button"
                                  className="p-0.5 rounded hover:bg-destructive/20 text-destructive"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    handleDeleteQuery(query);
                                  }}
                                >
                                  <Trash2 className="h-2.5 w-2.5" />
                                </button>
                              </div>
                            </div>
                          </TooltipTrigger>
                          <TooltipContent side="right" className="max-w-[200px]">
                            <div className="text-[10px] font-mono truncate">
                              {query.database}/{query.container}
                            </div>
                            <pre className="text-[9px] whitespace-pre-wrap mt-1 opacity-80">
                              {query.query.slice(0, 100)}
                            </pre>
                          </TooltipContent>
                        </Tooltip>
                      ))}
                    </div>
                  )}

                  {/* Connection Queries */}
                  {connectionQueries.length > 0 && (
                    <div>
                      <div className="px-2 py-0.5 text-[9px] uppercase tracking-wider text-muted-foreground/60 font-medium">
                        Connection
                      </div>
                      {connectionQueries.map((query) => (
                        <Tooltip key={query.id}>
                          <TooltipTrigger asChild>
                            <div className="group mx-0.5 flex items-center gap-1.5 rounded px-1.5 py-1 hover:bg-accent/30">
                              <Bookmark className="h-2.5 w-2.5 shrink-0 text-primary" />
                              <button
                                type="button"
                                className="min-w-0 flex-1 text-left"
                                onClick={() => applySavedQuery(query)}
                              >
                                <div className="truncate text-[11px]">{query.name}</div>
                              </button>
                              <div className="flex items-center gap-0.5 opacity-0 group-hover:opacity-100">
                                <button
                                  type="button"
                                  className="p-0.5 rounded hover:bg-accent"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    handleRenameQuery(query);
                                  }}
                                >
                                  <Pencil className="h-2.5 w-2.5" />
                                </button>
                                <button
                                  type="button"
                                  className="p-0.5 rounded hover:bg-destructive/20 text-destructive"
                                  onClick={(e) => {
                                    e.stopPropagation();
                                    handleDeleteQuery(query);
                                  }}
                                >
                                  <Trash2 className="h-2.5 w-2.5" />
                                </button>
                              </div>
                            </div>
                          </TooltipTrigger>
                          <TooltipContent side="right" className="max-w-[200px]">
                            <pre className="text-[9px] whitespace-pre-wrap">
                              {query.query.slice(0, 100)}
                            </pre>
                          </TooltipContent>
                        </Tooltip>
                      ))}
                    </div>
                  )}
                </>
              )}
            </div>
          </ScrollArea>
        )}

        {/* Create Database Dialog */}
        {activeConnectionId && (
          <CreateResourceDialog
            mode="database"
            connectionId={activeConnectionId}
            open={showCreateDatabase}
            onOpenChange={setShowCreateDatabase}
            onComplete={() => refresh(activeConnectionId)}
          />
        )}

        <SavedQueryActionDialog
          action={
            pendingAction ? { type: pendingAction.type, queryName: pendingAction.query.name } : null
          }
          renameValue={renameValue}
          onRenameChange={setRenameValue}
          onConfirm={confirmAction}
          onCancel={cancelAction}
        />
      </div>
    </TooltipProvider>
  );
}
