import { Box, FolderTree, Plug, Rocket } from "lucide-react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { QueryEditor } from "@/components/editor/QueryEditor";
import { QueryTabs } from "@/components/editor/QueryTabs";
import { QueryToolbar } from "@/components/editor/QueryToolbar";
import { ResultsPanel } from "@/components/results/ResultsPanel";
import { useConnectionStore } from "@/stores/connectionStore";
import { useQueryStore } from "@/stores/queryStore";

function HorizontalResizeHandle() {
  return (
    <Separator className="group relative flex h-[6px] items-center justify-center bg-transparent">
      <div className="absolute inset-x-0 top-1/2 h-[1px] -translate-y-1/2 bg-border transition-colors group-hover:bg-primary group-data-[resize-handle-active]:bg-primary" />
    </Separator>
  );
}

export function MainPanel() {
  const { tabs, activeTabId } = useQueryStore();
  const { connections, activeConnectionId, setShowManager } = useConnectionStore();
  const activeTab = tabs.find((t) => t.id === activeTabId);

  if (!activeTab) {
    const hasConnections = connections.length > 0;
    const hasActive = !!activeConnectionId;

    return (
      <div className="flex h-full flex-col items-center justify-center gap-6 bg-background p-6 text-muted-foreground">
        <div className="relative">
          <div className="absolute inset-0 rounded-full bg-cosmic-gradient opacity-30 blur-2xl" />
          <div className="relative grid h-16 w-16 place-items-center rounded-2xl border border-border/40 bg-card/60 backdrop-blur-sm">
            <Rocket className="h-8 w-8 text-cosmic-cyan" />
          </div>
        </div>
        <div className="max-w-md text-center">
          <p className="text-lg font-semibold text-foreground">
            {hasConnections
              ? hasActive
                ? "Pick a container to start querying"
                : "Connect to start querying"
              : "Welcome to Cosmonaut"}
          </p>
          <p className="mt-1.5 text-sm opacity-70">
            {hasConnections
              ? hasActive
                ? "Double-click any container in the explorer to open a query tab."
                : "Select a connection from the sidebar — Cosmonaut will load its databases automatically."
              : "Add your first Azure Cosmos DB connection to begin. You can paste a key or pick from your Azure CLI session."}
          </p>
        </div>
        <div className="grid w-full max-w-md grid-cols-3 gap-2 text-[11px]">
          <div className="flex flex-col items-center gap-1.5 rounded-lg border border-border/40 bg-card/40 px-2 py-3">
            {hasConnections ? (
              <FolderTree className="h-4 w-4 text-cosmic-cyan" />
            ) : (
              <Plug className="h-4 w-4 text-cosmic-cyan" />
            )}
            <span className="text-foreground">
              {hasConnections ? "1. Expand a database" : "1. Add connection"}
            </span>
          </div>
          <div className="flex flex-col items-center gap-1.5 rounded-lg border border-border/40 bg-card/40 px-2 py-3">
            <Box className="h-4 w-4 text-cosmic-violet" />
            <span className="text-foreground">2. Open container</span>
          </div>
          <div className="flex flex-col items-center gap-1.5 rounded-lg border border-border/40 bg-card/40 px-2 py-3">
            <Rocket className="h-4 w-4 text-cosmic-teal" />
            <span className="text-foreground">3. Run query</span>
          </div>
        </div>
        {!hasConnections && (
          <button
            type="button"
            onClick={() => setShowManager(true)}
            className="inline-flex h-8 items-center gap-2 rounded-md bg-primary px-4 text-xs font-semibold text-primary-foreground hover:brightness-110 active:brightness-95"
          >
            <Plug className="h-3.5 w-3.5" />
            Add your first connection
          </button>
        )}
      </div>
    );
  }

  return (
    <div className="flex h-full flex-col bg-background">
      <QueryTabs />
      <Group orientation="vertical">
        <Panel defaultSize="45%" minSize="15%">
          <div className="flex h-full flex-col">
            <QueryToolbar />
            <div className="flex-1 overflow-hidden">
              <QueryEditor />
            </div>
          </div>
        </Panel>
        <HorizontalResizeHandle />
        <Panel defaultSize="55%" minSize="15%">
          <ResultsPanel />
        </Panel>
      </Group>
    </div>
  );
}
