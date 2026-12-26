/**
 * Editor for a container's indexing policy.
 *
 * The policy is edited as JSON rather than through a form: Cosmos DB keeps
 * extending the shape — composite, spatial and vector indexes — and a form that
 * only knew today's fields would silently drop the rest when saving what it
 * understood. Checks happen before the save so an obvious mistake is caught
 * here rather than as a service rejection.
 */

import Editor from "@monaco-editor/react";
import { AlertTriangle, Loader2, RefreshCw } from "lucide-react";
import { useTheme } from "next-themes";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import { Button } from "@/components/ui/button";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import {
  checkIndexingPolicy,
  describeIndexingPolicy,
  formatIndexingPolicy,
  hasPolicyChanges,
} from "@/lib/indexingPolicy";
import { defineEditorThemes } from "@/lib/monacoTheme";
import type { ContainerIdentifier, IndexingPolicySnapshot } from "@/lib/types";

interface IndexingPolicyEditorProps {
  container: ContainerIdentifier;
  /** Whether the surrounding dialog is open, so a closed tab does not fetch. */
  active: boolean;
  onSaved?: () => void;
}

export function IndexingPolicyEditor({ container, active, onSaved }: IndexingPolicyEditorProps) {
  const [snapshot, setSnapshot] = useState<IndexingPolicySnapshot | null>(null);
  const [text, setText] = useState("");
  const { resolvedTheme } = useTheme();

  const applyLoaded = (loaded: IndexingPolicySnapshot) => {
    setSnapshot(loaded);
    setText(formatIndexingPolicy(loaded.indexing_policy));
  };

  const loadPolicy = useAsyncAction(
    async () => {
      const loaded = await commands.getContainerIndexingPolicy(container);
      applyLoaded(loaded);
      return loaded;
    },
    { errorMessage: "Failed to load indexing policy" },
  );

  const savePolicy = useAsyncAction(
    async (policy: Record<string, unknown>) => {
      const applied = await commands.applyContainerIndexingPolicy({
        connection_id: container.connection_id,
        database: container.database,
        container: container.container,
        indexing_policy: policy,
      });
      applyLoaded(applied);
      return applied;
    },
    { errorMessage: "Failed to apply indexing policy" },
  );

  // `loadPolicy.run` is stable by design, so the identifiers it closes over are
  // listed explicitly or the editor would keep showing the previous container.
  useEffect(() => {
    if (!active) return;
    setSnapshot(null);
    void loadPolicy.run();
  }, [active, loadPolicy.run]);

  const check = checkIndexingPolicy(text);
  const isDirty = snapshot ? hasPolicyChanges(text, snapshot.indexing_policy) : false;
  const isBusy = loadPolicy.isPending || savePolicy.isPending;

  // Only reachable while the policy parses — Save is disabled otherwise, and the
  // reason is already on screen next to the editor.
  const handleSave = async (policy: Record<string, unknown>) => {
    const applied = await savePolicy.run(policy);
    // On failure the hook has reported it; the edit stays so it can be retried.
    if (!applied) return;
    toast.success("Indexing policy applied");
    onSaved?.();
  };

  if (!snapshot) {
    return (
      <div className="py-8 text-center text-sm text-muted-foreground">
        {loadPolicy.isPending ? "Loading indexing policy..." : "No indexing policy loaded."}
      </div>
    );
  }

  return (
    <div className="space-y-2">
      <div className="flex items-center justify-between gap-2">
        <span className="truncate text-xs text-muted-foreground">
          {describeIndexingPolicy(snapshot.indexing_policy)}
        </span>
        <Button
          variant="bezel"
          size="sm"
          onClick={() => void loadPolicy.run()}
          disabled={isBusy}
          aria-label="Reload policy"
        >
          <RefreshCw className={`h-3 w-3 ${loadPolicy.isPending ? "animate-spin" : ""}`} />
          Reload
        </Button>
      </div>

      <div className="h-64 overflow-hidden rounded-md border">
        <Editor
          height="100%"
          language="json"
          theme={resolvedTheme === "light" ? "vs" : "cosmonaut-dark"}
          value={text}
          beforeMount={defineEditorThemes}
          onChange={(value) => setText(value ?? "")}
          options={{
            minimap: { enabled: false },
            fontFamily: '"JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, monospace',
            fontSize: 12,
            lineNumbers: "on",
            scrollBeyondLastLine: false,
            automaticLayout: true,
            tabSize: 2,
            padding: { top: 8 },
          }}
        />
      </div>

      {check.ok ? (
        <p className="flex items-start gap-1.5 text-xs text-muted-foreground">
          <AlertTriangle className="mt-0.5 h-3 w-3 shrink-0" />
          Saving replaces the whole policy. Cosmos DB reindexes in the background; queries keep
          working meanwhile, on the old index until it finishes.
        </p>
      ) : (
        <p role="alert" className="text-xs text-destructive">
          {check.error}
        </p>
      )}

      <div className="flex justify-end gap-2">
        <Button variant="bezel" onClick={() => applyLoaded(snapshot)} disabled={isBusy || !isDirty}>
          Revert
        </Button>
        <Button
          onClick={() => check.ok && handleSave(check.policy)}
          disabled={isBusy || !isDirty || !check.ok}
        >
          {savePolicy.isPending ? (
            <>
              <Loader2 className="h-4 w-4 animate-spin mr-2" />
              Applying...
            </>
          ) : (
            "Save policy"
          )}
        </Button>
      </div>
    </div>
  );
}
