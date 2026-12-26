import { Box, Clock, Database, Gauge, Hash, Zap } from "lucide-react";
import { useState } from "react";
import { ThirdPartyNoticesDialog } from "@/components/dialogs/ThirdPartyNoticesDialog";
import { useAppVersion } from "@/hooks/useAppVersion";
import { useConnectionStore } from "@/stores/connectionStore";
import { useQueryStore } from "@/stores/queryStore";

export function StatusBar() {
  const { connections, activeConnectionId } = useConnectionStore();
  const { tabs, activeTabId } = useQueryStore();
  const version = useAppVersion();
  const [showLicenses, setShowLicenses] = useState(false);

  const activeConnection = connections.find((c) => c.id === activeConnectionId);
  const activeTab = tabs.find((t) => t.id === activeTabId);
  const result = activeTab?.result;

  return (
    <div className="flex h-6 items-center justify-between border-t border-border/60 bg-card/50 px-3 text-[11px] text-muted-foreground backdrop-blur-sm">
      <div className="flex min-w-0 items-center gap-3">
        <div className="flex shrink-0 items-center gap-1.5">
          <div className="relative h-3.5 w-3.5 shrink-0 overflow-hidden rounded-[4px]">
            <div className="absolute inset-0 bg-cosmic-gradient opacity-90" />
            <img src="/app-icon.png" alt="" className="relative h-full w-full" />
          </div>
          <span className="font-medium text-foreground/70">Cosmonaut</span>
          {version && <span className="font-mono opacity-50">v{version}</span>}
          <button
            type="button"
            className="rounded opacity-70 outline-none hover:text-foreground hover:opacity-100 focus-visible:ring-2 focus-visible:ring-ring/60"
            onClick={() => setShowLicenses(true)}
          >
            Licenses
          </button>
          <ThirdPartyNoticesDialog open={showLicenses} onOpenChange={setShowLicenses} />
        </div>
        <span className="text-border">|</span>
        <div className="flex items-center gap-1.5">
          <span className="relative flex h-1.5 w-1.5 shrink-0">
            <span
              className={
                activeConnection
                  ? "absolute inset-0 rounded-full bg-cosmic-success/40 animate-pulse-dot"
                  : ""
              }
            />
            <span
              className={`relative h-1.5 w-1.5 rounded-full ${
                activeConnection ? "bg-cosmic-success" : "bg-muted-foreground/40"
              }`}
            />
          </span>
          <span className="truncate">
            {activeConnection ? activeConnection.name : "Disconnected"}
          </span>
        </div>

        {activeTab && (
          <>
            <span className="text-border">|</span>
            <div className="flex items-center gap-1.5">
              <Database className="h-3 w-3 text-cosmic-cyan/70" />
              <span className="truncate font-mono">{activeTab.database}</span>
              <span className="opacity-40">/</span>
              <Box className="h-3 w-3 text-cosmic-violet/70" />
              <span className="truncate font-mono">{activeTab.container}</span>
            </div>
          </>
        )}
      </div>

      <div className="flex shrink-0 items-center gap-2">
        {result && (
          <>
            <span
              className="flex items-center gap-1 rounded bg-muted/50 px-1.5 py-px font-mono tabular-nums"
              title="Row count"
            >
              <Hash className="h-2.5 w-2.5 text-cosmic-cyan" />
              {result.count}
            </span>
            <span
              className="flex items-center gap-1 rounded bg-muted/50 px-1.5 py-px font-mono tabular-nums"
              title="Request units"
            >
              <Zap className="h-2.5 w-2.5 text-cosmic-warning" />
              {result.request_charge.toFixed(2)} RU
            </span>
            <span
              className="flex items-center gap-1 rounded bg-muted/50 px-1.5 py-px font-mono tabular-nums"
              title="Server-side duration"
            >
              <Clock className="h-2.5 w-2.5 text-cosmic-violet" />
              {result.duration_ms}ms
            </span>
            <span
              className="flex items-center gap-1 rounded bg-muted/50 px-1.5 py-px font-mono tabular-nums"
              title="RU consumed per second"
            >
              <Gauge className="h-2.5 w-2.5 text-cosmic-teal" />
              {result.ru_per_sec.toFixed(1)} RU/s
            </span>
          </>
        )}
        {!result && (
          <span className="font-mono opacity-50">
            <kbd className="rounded border border-border/60 bg-muted/30 px-1 py-px">⌘↵</kbd> to run
          </span>
        )}
      </div>
    </div>
  );
}
