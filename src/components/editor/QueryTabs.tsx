import { Box, Database, Lock, X } from "lucide-react";
import { Tooltip, TooltipContent, TooltipProvider, TooltipTrigger } from "@/components/ui/tooltip";
import { cn } from "@/lib/utils";
import { useQueryStore } from "@/stores/queryStore";

export function QueryTabs() {
  const { tabs, activeTabId, setActiveTab, closeTab } = useQueryStore();

  if (tabs.length === 0) return null;

  return (
    <TooltipProvider delayDuration={400}>
      <div className="flex h-9 items-stretch border-b border-border/60 bg-gradient-to-b from-muted/30 to-transparent overflow-x-auto">
        {tabs.map((tab) => {
          const isActive = tab.id === activeTabId;
          const hasEncryption = !!tab.clientEncryptionPolicy;
          return (
            <Tooltip key={tab.id}>
              <div
                className={cn(
                  "group relative flex h-full min-w-0 max-w-[220px] items-center text-xs transition-colors",
                  isActive
                    ? "bg-background text-foreground"
                    : "text-muted-foreground hover:bg-muted/40 hover:text-foreground",
                )}
              >
                {isActive && <span className="absolute inset-x-0 top-0 h-[2px] bg-primary" />}
                <TooltipTrigger asChild>
                  <button
                    type="button"
                    className="flex h-full min-w-0 flex-1 cursor-pointer items-center gap-2 px-3 pr-1 text-left"
                    onClick={() => setActiveTab(tab.id)}
                  >
                    <Box
                      className={cn(
                        "h-3.5 w-3.5 shrink-0",
                        isActive ? "text-primary" : "text-muted-foreground",
                      )}
                    />
                    <span className="min-w-0 flex-1 truncate font-medium">{tab.title}</span>
                    {hasEncryption && (
                      <Lock
                        className={cn(
                          "h-2.5 w-2.5 shrink-0",
                          isActive ? "text-amber-400" : "text-amber-500/60",
                        )}
                      />
                    )}
                  </button>
                </TooltipTrigger>
                <button
                  type="button"
                  className={cn(
                    "mr-2 shrink-0 rounded p-0.5 transition-opacity",
                    isActive
                      ? "opacity-60 hover:opacity-100 hover:bg-accent"
                      : "opacity-0 group-hover:opacity-60 hover:!opacity-100 hover:bg-accent",
                  )}
                  onClick={() => closeTab(tab.id)}
                  title="Close tab"
                >
                  <X className="h-3 w-3" />
                </button>
              </div>
              <TooltipContent side="bottom" className="max-w-xs">
                <div className="space-y-1">
                  <div className="font-medium">{tab.container}</div>
                  <div className="flex items-center gap-1.5 text-xs text-muted-foreground">
                    <Database className="h-3 w-3" />
                    <span>{tab.database}</span>
                  </div>
                  <div className="text-xs text-muted-foreground font-mono">
                    PK: {tab.partitionKeyPaths.join(", ")}
                  </div>
                  {tab.useCrossPartition && (
                    <div className="text-xs text-amber-500">Cross-partition query</div>
                  )}
                  {hasEncryption && (
                    <div className="flex items-center gap-1 text-xs text-amber-500">
                      <Lock className="h-3 w-3" />
                      Always Encrypted
                    </div>
                  )}
                </div>
              </TooltipContent>
            </Tooltip>
          );
        })}
      </div>
    </TooltipProvider>
  );
}
