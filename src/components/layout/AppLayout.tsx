import { ChevronDown, Lock, Plug, Plus, WandSparkles } from "lucide-react";
import { useState } from "react";
import { Group, Panel, Separator } from "react-resizable-panels";
import { AiSettingsDialog } from "@/components/dialogs/AiSettingsDialog";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuItem,
  DropdownMenuLabel,
  DropdownMenuSeparator,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";
import { TooltipProvider } from "@/components/ui/tooltip";
import { useConnectionStore } from "@/stores/connectionStore";
import { useExplorerStore } from "@/stores/explorerStore";
import { AppearanceMenu } from "./AppearanceMenu";
import { MainPanel } from "./MainPanel";
import { Sidebar } from "./Sidebar";
import { StatusBar } from "./StatusBar";

function ResizeHandle({ id }: { id?: string }) {
  return (
    <Separator
      id={id}
      className="group relative flex w-[6px] items-center justify-center bg-transparent"
    >
      <div className="absolute inset-y-0 left-1/2 w-[1px] -translate-x-1/2 bg-border transition-colors group-hover:bg-primary group-data-[resize-handle-active]:bg-primary" />
    </Separator>
  );
}

function ConnectionSwitcher() {
  const { connections, activeConnectionId, setActiveConnection, setShowManager } =
    useConnectionStore();
  const { loadDatabases } = useExplorerStore();
  const activeConnection = connections.find((c) => c.id === activeConnectionId);

  const handlePick = async (id: string) => {
    setActiveConnection(id);
    try {
      await loadDatabases(id);
    } catch {
      // toast handled in store consumers
    }
  };

  if (connections.length === 0) {
    return (
      <Button
        variant="bezel"
        size="sm"
        data-tauri-drag-region="false"
        className="gap-1.5 border-dashed"
        onClick={() => setShowManager(true)}
      >
        <Plus className="h-3 w-3" />
        Add connection
      </Button>
    );
  }

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <button
          type="button"
          data-tauri-drag-region="false"
          className="group flex h-7 items-center gap-2 rounded-md border border-border/60 bg-card/60 px-2 text-xs transition-colors hover:border-primary/40 hover:bg-accent/50"
        >
          {activeConnection ? (
            <>
              <span className="relative flex h-2 w-2 shrink-0">
                <span className="absolute inset-0 rounded-full bg-cosmic-success/40 animate-pulse-dot" />
                <span className="relative h-2 w-2 rounded-full bg-cosmic-success" />
              </span>
              <span className="max-w-[180px] truncate font-medium">{activeConnection.name}</span>
              {activeConnection.decryption_profile && (
                <Lock className="h-2.5 w-2.5 text-amber-400/80" />
              )}
            </>
          ) : (
            <>
              <span className="h-2 w-2 shrink-0 rounded-full bg-muted-foreground/40" />
              <span className="text-muted-foreground">No connection</span>
            </>
          )}
          <ChevronDown className="h-3 w-3 text-muted-foreground opacity-60 transition-opacity group-hover:opacity-100" />
        </button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="start" className="w-72">
        <DropdownMenuLabel className="text-[10px] uppercase tracking-wider text-muted-foreground">
          Connections
        </DropdownMenuLabel>
        {connections.map((conn) => {
          const isActive = conn.id === activeConnectionId;
          return (
            <DropdownMenuItem
              key={conn.id}
              className="flex items-center gap-2 py-1 text-sm"
              onSelect={() => handlePick(conn.id)}
            >
              <span
                className={`h-2 w-2 shrink-0 rounded-full ${isActive ? "bg-cosmic-success" : "bg-muted-foreground/40"}`}
              />
              <div className="min-w-0 flex-1">
                <div className="truncate font-medium">{conn.name}</div>
                <div className="truncate text-[10px] text-muted-foreground font-mono">
                  {conn.endpoint}
                </div>
              </div>
              {conn.decryption_profile && <Lock className="h-3 w-3 text-amber-400/80" />}
            </DropdownMenuItem>
          );
        })}
        <DropdownMenuSeparator />
        <DropdownMenuItem className="text-sm" onSelect={() => setShowManager(true)}>
          <Plug className="h-3.5 w-3.5 mr-2" />
          Manage connections…
        </DropdownMenuItem>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}

export function AppLayout() {
  const [aiSettingsOpen, setAiSettingsOpen] = useState(false);

  return (
    <TooltipProvider delayDuration={1000}>
      <div data-app-root className="flex h-full flex-col bg-background text-foreground">
        {/* Toolbar. On macOS the traffic lights float over the left edge, so
            the content is inset past them. */}
        <div
          data-tauri-drag-region
          className="flex h-[var(--h-toolbar)] shrink-0 items-center gap-2 border-b border-border/60 bg-card/40 pl-2 pr-2 backdrop-blur-xl"
        >
          <ConnectionSwitcher />

          <div className="ml-auto flex items-center gap-1" data-tauri-drag-region="false">
            <Button
              variant="ghost"
              size="icon"
              aria-label="AI Query settings"
              title="AI Query settings"
              onClick={() => setAiSettingsOpen(true)}
            >
              <WandSparkles />
            </Button>
            <AppearanceMenu />
          </div>
          <AiSettingsDialog open={aiSettingsOpen} onOpenChange={setAiSettingsOpen} />
        </div>

        {/* Main content */}
        <div className="flex-1 overflow-hidden">
          <Group orientation="horizontal">
            <Panel defaultSize="22%" minSize="12%" maxSize="45%">
              <Sidebar />
            </Panel>
            <ResizeHandle id="sidebar-handle" />
            <Panel defaultSize="78%" minSize="35%">
              <MainPanel />
            </Panel>
          </Group>
        </div>

        {/* Status bar */}
        <StatusBar />
      </div>
    </TooltipProvider>
  );
}
