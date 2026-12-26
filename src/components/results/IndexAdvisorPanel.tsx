import { CheckCircle2, Loader2, Wand2 } from "lucide-react";
import { useEffect, useMemo, useState } from "react";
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
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import { buildIndexAdvisorSuggestion } from "@/lib/indexAdvisor";
import type { IndexingPolicySnapshot } from "@/lib/types";
import { useQueryStore } from "@/stores/queryStore";

function toPrettyJson(value: unknown): string {
  try {
    return JSON.stringify(value, null, 2);
  } catch {
    return String(value);
  }
}

export function IndexAdvisorPanel() {
  const { tabs, activeTabId } = useQueryStore();
  const activeTab = tabs.find((tab) => tab.id === activeTabId);
  const [policySnapshot, setPolicySnapshot] = useState<IndexingPolicySnapshot | null>(null);
  const [isApplyDialogOpen, setIsApplyDialogOpen] = useState(false);

  const connectionId = activeTab?.connectionId;
  const database = activeTab?.database;
  const container = activeTab?.container;

  const loadPolicy = useAsyncAction(
    async (ident: { connection_id: string; database: string; container: string }) => {
      const snapshot = await commands.getContainerIndexingPolicy(ident);
      setPolicySnapshot(snapshot);
      return snapshot;
    },
    { errorMessage: "Failed to load indexing policy" },
  );

  useEffect(() => {
    if (!connectionId || !database || !container) return;
    setPolicySnapshot(null);
    void loadPolicy.run({ connection_id: connectionId, database, container });
  }, [connectionId, database, container, loadPolicy.run]);

  const applyPolicy = useAsyncAction(
    async (indexingPolicy: Record<string, unknown>) => {
      if (!connectionId || !database || !container) return null;
      const applied = await commands.applyContainerIndexingPolicy({
        connection_id: connectionId,
        database,
        container,
        indexing_policy: indexingPolicy,
      });
      setPolicySnapshot(applied);
      return applied;
    },
    {
      errorMessage: "Failed to apply indexing policy",
      successMessage: "Indexing policy applied",
    },
  );

  const suggestion = useMemo(() => {
    if (!activeTab || !policySnapshot) return null;
    return buildIndexAdvisorSuggestion(activeTab.query, policySnapshot.indexing_policy);
  }, [activeTab, policySnapshot]);

  if (!activeTab) return null;

  const hasDiff =
    !!suggestion &&
    (suggestion.diff.addedIncludedPaths.length > 0 ||
      suggestion.diff.addedExcludedPaths.length > 0 ||
      suggestion.diff.addedCompositeIndexes.length > 0);

  const handleApply = async () => {
    if (!suggestion) return;
    const applied = await applyPolicy.run(suggestion.suggestedPolicy);
    if (applied) setIsApplyDialogOpen(false);
  };

  return (
    <div className="mt-4 rounded-md border border-border bg-card p-3">
      <div className="mb-2 flex items-center justify-between">
        <div className="text-xs font-medium uppercase tracking-wide text-muted-foreground">
          Index Advisor
        </div>
        <Badge variant="outline" className="text-[10px]">
          Composite + include/exclude diff
        </Badge>
      </div>

      {loadPolicy.isPending ? (
        <div className="flex items-center gap-2 py-3 text-xs text-muted-foreground">
          <Loader2 className="h-3.5 w-3.5 animate-spin" />
          Loading container indexing policy...
        </div>
      ) : !policySnapshot || !suggestion ? (
        <div className="py-3 text-xs text-muted-foreground">
          Advisor unavailable for this container.
        </div>
      ) : (
        <>
          <div className="mb-2 flex flex-wrap gap-2">
            {hasDiff ? (
              <Badge className="bg-cosmic-teal/20 text-cosmic-teal border-cosmic-teal/30">
                <CheckCircle2 className="h-3 w-3" />
                Ready to apply
              </Badge>
            ) : (
              <Badge variant="outline">No policy changes needed</Badge>
            )}
            <Badge variant="outline">Container: {activeTab.container}</Badge>
          </div>

          <div className="grid gap-3 md:grid-cols-2">
            <div className="rounded border border-border bg-card p-2">
              <div className="mb-1 text-[11px] font-medium text-muted-foreground">
                Policy Diff Preview
              </div>
              <div className="space-y-1 text-xs">
                <div>+ Included paths: {suggestion.diff.addedIncludedPaths.length}</div>
                <div>+ Excluded paths: {suggestion.diff.addedExcludedPaths.length}</div>
                <div>+ Composite indexes: {suggestion.diff.addedCompositeIndexes.length}</div>
              </div>
              {suggestion.notes.length > 0 && (
                <div className="mt-2 space-y-1 text-[11px] text-muted-foreground">
                  {suggestion.notes.map((note) => (
                    <div key={note}>{note}</div>
                  ))}
                </div>
              )}
            </div>

            <div className="rounded border border-border bg-card p-2">
              <div className="mb-1 text-[11px] font-medium text-muted-foreground">
                Suggested Additions
              </div>
              <div className="space-y-1 text-[11px]">
                {suggestion.diff.addedIncludedPaths.map((path) => (
                  <div key={`i-${path}`}>
                    include: <span className="font-mono">{path}</span>
                  </div>
                ))}
                {suggestion.diff.addedExcludedPaths.map((path) => (
                  <div key={`e-${path}`}>
                    exclude: <span className="font-mono">{path}</span>
                  </div>
                ))}
                {suggestion.diff.addedCompositeIndexes.map((composite) => (
                  <div key={`c-${composite.join("|")}`}>
                    composite: <span className="font-mono">{composite.join(", ")}</span>
                  </div>
                ))}
                {!hasDiff && <div className="text-muted-foreground">No additions required.</div>}
              </div>
            </div>
          </div>

          <div className="mt-3 flex items-center gap-2">
            <Button
              size="sm"
              className="h-8 text-xs"
              disabled={!hasDiff || applyPolicy.isPending}
              onClick={() => setIsApplyDialogOpen(true)}
            >
              <Wand2 className="mr-1 h-3.5 w-3.5" />
              Apply to container
            </Button>
          </div>

          <Dialog open={isApplyDialogOpen} onOpenChange={setIsApplyDialogOpen}>
            <DialogContent className="max-w-3xl">
              <DialogHeader>
                <DialogTitle>Apply Indexing Policy</DialogTitle>
                <DialogDescription>
                  This updates the container indexing policy immediately. Review the preview before
                  applying.
                </DialogDescription>
              </DialogHeader>
              <div className="grid max-h-[60vh] gap-3 overflow-auto md:grid-cols-2">
                <div className="rounded border border-border bg-muted/20 p-2">
                  <div className="mb-1 text-xs font-medium">Current policy</div>
                  <pre className="overflow-auto text-[11px]">
                    {toPrettyJson(policySnapshot.indexing_policy)}
                  </pre>
                </div>
                <div className="rounded border border-border bg-muted/20 p-2">
                  <div className="mb-1 text-xs font-medium">Suggested policy</div>
                  <pre className="overflow-auto text-[11px]">
                    {toPrettyJson(suggestion.suggestedPolicy)}
                  </pre>
                </div>
              </div>
              <DialogFooter>
                <Button variant="bezel" onClick={() => setIsApplyDialogOpen(false)}>
                  Cancel
                </Button>
                <Button onClick={handleApply} disabled={applyPolicy.isPending}>
                  {applyPolicy.isPending ? (
                    <>
                      <Loader2 className="mr-1 h-3.5 w-3.5 animate-spin" />
                      Applying...
                    </>
                  ) : (
                    "Apply policy"
                  )}
                </Button>
              </DialogFooter>
            </DialogContent>
          </Dialog>
        </>
      )}
    </div>
  );
}
