import { listen } from "@tauri-apps/api/event";
import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { AlertTriangle, Loader2 } from "lucide-react";
import { useEffect, useState } from "react";
import { toast } from "sonner";
import {
  type ContainerAction,
  ContainerActionMenu,
} from "@/components/dialogs/ContainerActionMenu";
import { ImportOutcome } from "@/components/dialogs/ImportOutcome";
import { Button } from "@/components/ui/button";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { Input } from "@/components/ui/input";
import * as commands from "@/lib/commands";
import { formatError } from "@/lib/errors";
import { formatBytes, formatDuration } from "@/lib/format";

import type { ContainerIdentifier, ExportToFileResult, ImportResult } from "@/lib/types";

type ActionType = ContainerAction | null;

interface ContainerActionProgressPayload {
  operation: string;
  stage: string;
  message: string;
  connectionId: string;
  database: string;
  container: string;
  processed?: number;
  total?: number;
}

interface ContainerActionsDialogProps {
  open: boolean;
  onOpenChange: (open: boolean) => void;
  container: ContainerIdentifier & { partitionKeyPaths: string[] };
  onComplete?: () => void;
}

export function ContainerActionsDialog({
  open,
  onOpenChange,
  container,
  onComplete,
}: ContainerActionsDialogProps) {
  const [action, setAction] = useState<ActionType>(null);
  const [isProcessing, setIsProcessing] = useState(false);
  const [result, setResult] = useState<ImportResult | null>(null);
  const [exportResult, setExportResult] = useState<ExportToFileResult | null>(null);
  const [restoreData, setRestoreData] = useState(true);
  const [copyData, setCopyData] = useState(true);
  const [targetContainerName, setTargetContainerName] = useState("");
  const [statusMessage, setStatusMessage] = useState<string | null>(null);
  const [progress, setProgress] = useState<{ processed: number; total: number } | null>(null);
  const [isCancelling, setIsCancelling] = useState(false);
  // Shown in the dialog and not only as a toast: after the container is deleted
  // the message holds the location of the only copy of its documents.
  const [recreateError, setRecreateError] = useState<string | null>(null);

  // Recreate restores into the same container; duplicate writes into the new
  // one. Cancellation addresses a job by the container it writes to, so the
  // target has to follow the action.
  const jobContainer = action === "duplicate" ? targetContainerName.trim() : container.container;

  const handleCancelJob = async () => {
    setIsCancelling(true);
    try {
      const cancelled = await commands.cancelContainerJob({
        connection_id: container.connection_id,
        database: container.database,
        container: jobContainer,
      });
      if (cancelled) {
        setStatusMessage("Stopping after the current document...");
      } else {
        // Either the write phase has not started yet or it already finished.
        toast.info("Nothing to cancel right now");
        setIsCancelling(false);
      }
    } catch (err) {
      setIsCancelling(false);
      toast.error(`Cancel failed: ${formatError(err)}`);
    }
  };

  // A value rather than a component: a component declared here would be a new
  // type every render and remount the button, dropping keyboard focus.
  const cancelJobButton = (
    <Button variant="bezel" onClick={handleCancelJob} disabled={isCancelling}>
      {isCancelling ? "Cancelling..." : "Cancel job"}
    </Button>
  );

  useEffect(() => {
    let unlisten: (() => void) | undefined;

    const subscribe = async () => {
      unlisten = await listen<ContainerActionProgressPayload>(
        "container-action-progress",
        (event) => {
          const payload = event.payload;
          if (
            payload.connectionId !== container.connection_id ||
            payload.database !== container.database
          ) {
            return;
          }

          if (action === "duplicate") {
            const normalizedTarget = targetContainerName.trim();
            const isSourceContainer = payload.container === container.container;
            const isTargetContainer =
              normalizedTarget.length > 0 && payload.container === normalizedTarget;
            if (!isSourceContainer && !isTargetContainer) {
              return;
            }
          } else if (payload.container !== container.container) {
            return;
          }

          if (
            (action === "import" && payload.operation !== "import_from_file") ||
            (action === "recreate" &&
              payload.operation !== "recreate_container" &&
              payload.operation !== "import_from_file") ||
            (action === "duplicate" &&
              payload.operation !== "duplicate_container" &&
              payload.operation !== "import_from_file")
          ) {
            return;
          }

          setStatusMessage(payload.message);
          if (typeof payload.processed === "number" && typeof payload.total === "number") {
            setProgress({ processed: payload.processed, total: payload.total });
          }
        },
      );
    };

    if (
      open &&
      isProcessing &&
      (action === "import" || action === "recreate" || action === "duplicate")
    ) {
      void subscribe();
    }

    return () => {
      if (unlisten) {
        unlisten();
      }
    };
  }, [
    open,
    isProcessing,
    action,
    targetContainerName,
    container.connection_id,
    container.database,
    container.container,
  ]);

  const handleExport = async () => {
    try {
      // Show save dialog FIRST so user can cancel before long operation
      const filePath = await saveDialog({
        defaultPath: `${container.container}-export.json`,
        filters: [{ name: "JSON", extensions: ["json"] }],
      });

      if (!filePath) return; // User cancelled

      setIsProcessing(true);
      setResult(null);
      setExportResult(null);
      setStatusMessage("Exporting documents... (streaming to file)");
      setProgress(null);

      // Use streaming export that writes directly to file
      const exportRes = await commands.exportContainerToFile({
        connection_id: container.connection_id,
        database: container.database,
        container: container.container,
        file_path: filePath,
      });

      setExportResult(exportRes);
      setStatusMessage(null);
      toast.success(
        `Exported ${exportRes.document_count} documents (${formatBytes(exportRes.file_size_bytes)}) in ${formatDuration(exportRes.duration_ms)}`,
      );
      onComplete?.();
    } catch (err) {
      setStatusMessage(null);
      toast.error(`Export failed: ${formatError(err)}`);
    } finally {
      setIsProcessing(false);
      setIsCancelling(false);
    }
  };

  const handleImport = async () => {
    try {
      const filePath = await openDialog({
        filters: [{ name: "JSON", extensions: ["json"] }],
        multiple: false,
      });

      if (!filePath) return; // User cancelled

      setIsProcessing(true);
      setResult(null);
      setExportResult(null);
      setStatusMessage("Importing documents... (this may take a while for large files)");
      setProgress(null);

      const pkPath = container.partitionKeyPaths[0] || "/id";

      // Use streaming import that reads from file
      const importResult = await commands.importFromFile({
        connection_id: container.connection_id,
        database: container.database,
        container: container.container,
        file_path: filePath as string,
        partition_key_path: pkPath,
      });

      setResult(importResult);
      setStatusMessage(null);

      if (importResult.aborted) {
        toast.warning(
          `Import cancelled after ${importResult.imported_count} documents (already-written documents were kept)`,
        );
      } else if (importResult.failed_count === 0) {
        toast.success(
          `Imported ${importResult.imported_count} documents in ${formatDuration(importResult.duration_ms)}`,
        );
      } else {
        toast.warning(
          `Imported ${importResult.imported_count}, failed ${importResult.failed_count}`,
        );
      }
      onComplete?.();
    } catch (err) {
      setStatusMessage(null);
      toast.error(`Import failed: ${formatError(err)}`);
    } finally {
      setIsProcessing(false);
      setIsCancelling(false);
    }
  };

  const handleRecreate = async () => {
    setIsProcessing(true);
    setRecreateError(null);
    setResult(null);
    setExportResult(null);
    setStatusMessage(restoreData ? "Backing up and recreating..." : "Recreating container...");
    setProgress(null);

    try {
      const importResult = await commands.recreateContainer({
        connection_id: container.connection_id,
        database: container.database,
        container: container.container,
        restore_data: restoreData,
      });

      setResult(importResult);
      setStatusMessage(null);

      if (importResult.aborted) {
        toast.warning(
          `Restore cancelled after ${importResult.imported_count} documents — the container was recreated but is only partly restored`,
        );
      } else if (importResult.failed_count > 0 || importResult.backup_path) {
        toast.warning(
          `Container recreated, but only ${importResult.imported_count} documents were restored (${importResult.failed_count} failed)`,
        );
      } else if (restoreData) {
        toast.success(`Container recreated with ${importResult.imported_count} documents restored`);
      } else {
        toast.success("Container recreated (empty)");
      }
      onComplete?.();
    } catch (err) {
      setStatusMessage(null);
      setRecreateError(formatError(err));
      toast.error(`Recreate failed: ${formatError(err)}`);
    } finally {
      setIsProcessing(false);
      setIsCancelling(false);
    }
  };

  const handleDuplicate = async () => {
    const target = targetContainerName.trim();
    if (!target) {
      toast.error("Target container name is required");
      return;
    }
    if (target === container.container) {
      toast.error("Target container must be different from source");
      return;
    }

    setIsProcessing(true);
    setResult(null);
    setExportResult(null);
    setStatusMessage(
      copyData ? "Duplicating container with data..." : "Creating duplicate container...",
    );
    setProgress(null);

    try {
      const duplicateResult = await commands.duplicateContainer({
        connection_id: container.connection_id,
        database: container.database,
        source_container: container.container,
        target_container: target,
        copy_data: copyData,
      });

      setResult(duplicateResult);
      setStatusMessage(null);

      if (duplicateResult.aborted) {
        toast.warning(
          `Copy cancelled after ${duplicateResult.imported_count} documents — ${target} exists but holds only part of the data`,
        );
      } else if (copyData) {
        toast.success(`Container duplicated: ${duplicateResult.imported_count} documents copied`);
      } else {
        toast.success("Container duplicated without data copy");
      }
      onComplete?.();
    } catch (err) {
      setStatusMessage(null);
      toast.error(`Duplicate failed: ${formatError(err)}`);
    } finally {
      setIsProcessing(false);
      setIsCancelling(false);
    }
  };

  const handleClose = () => {
    setAction(null);
    setResult(null);
    setRecreateError(null);
    setProgress(null);
    setStatusMessage(null);
    setTargetContainerName("");
    setCopyData(true);
    setIsCancelling(false);
    onOpenChange(false);
  };

  return (
    <Dialog open={open} onOpenChange={handleClose}>
      <DialogContent className="sm:max-w-lg">
        <DialogHeader>
          <DialogTitle>Container Actions</DialogTitle>
          <DialogDescription>
            {container.database} / {container.container}
          </DialogDescription>
        </DialogHeader>

        {!action && <ContainerActionMenu onSelect={setAction} />}

        {action === "export" && (
          <div className="space-y-4 py-4">
            <p className="text-sm text-muted-foreground">
              Export all documents from this container to a JSON file. Streams directly to disk for
              efficient handling of large datasets (1GB+).
            </p>
            {statusMessage && (
              <div className="rounded-md bg-muted/50 p-3 text-sm">
                <div className="flex items-center gap-2">
                  <Loader2 className="h-4 w-4 animate-spin" />
                  <span>{statusMessage}</span>
                </div>
              </div>
            )}
            {exportResult && (
              <div className="rounded-md border border-cosmic-teal/30 bg-cosmic-teal/10 p-3 space-y-1">
                <div className="text-sm text-cosmic-teal">✓ Export complete</div>
                <div className="text-sm">
                  Documents:{" "}
                  <span className="font-medium">
                    {exportResult.document_count.toLocaleString()}
                  </span>
                </div>
                <div className="text-xs text-muted-foreground">
                  {formatBytes(exportResult.file_size_bytes)} •{" "}
                  {formatDuration(exportResult.duration_ms)}
                </div>
              </div>
            )}
            <DialogFooter>
              <Button variant="bezel" onClick={() => setAction(null)} disabled={isProcessing}>
                {exportResult ? "Done" : "Back"}
              </Button>
              {!exportResult && (
                <Button onClick={handleExport} disabled={isProcessing}>
                  {isProcessing ? (
                    <>
                      <Loader2 className="h-4 w-4 animate-spin mr-2" />
                      Exporting...
                    </>
                  ) : (
                    "Choose Location & Export"
                  )}
                </Button>
              )}
            </DialogFooter>
          </div>
        )}

        {action === "import" && (
          <div className="space-y-4 py-4">
            <p className="text-sm text-muted-foreground">
              Import documents from a JSON export file. Supports large files (1GB+). Documents will
              be upserted (inserted or updated if they exist).
            </p>
            <div className="rounded-md bg-muted/50 p-3 text-sm">
              <div className="font-medium">Partition Key</div>
              <code className="text-xs">{container.partitionKeyPaths[0] || "/id"}</code>
            </div>
            {statusMessage && (
              <div className="rounded-md bg-cosmic-cyan/10 p-3 text-sm">
                <div className="flex items-center gap-2">
                  <Loader2 className="h-4 w-4 animate-spin text-cosmic-cyan" />
                  <span>{statusMessage}</span>
                </div>
                {progress && progress.total > 0 && (
                  <div className="mt-2 text-xs text-muted-foreground">
                    {progress.processed.toLocaleString()} / {progress.total.toLocaleString()} (
                    {Math.round((progress.processed / progress.total) * 100)}%)
                  </div>
                )}
              </div>
            )}
            {result && <ImportOutcome result={result} />}
            <DialogFooter>
              <Button variant="bezel" onClick={() => setAction(null)} disabled={isProcessing}>
                {result ? "Done" : "Back"}
              </Button>
              {isProcessing && cancelJobButton}
              {!result && (
                <Button onClick={handleImport} disabled={isProcessing}>
                  {isProcessing ? (
                    <>
                      <Loader2 className="h-4 w-4 animate-spin mr-2" />
                      Importing...
                    </>
                  ) : (
                    "Select File & Import"
                  )}
                </Button>
              )}
            </DialogFooter>
          </div>
        )}

        {action === "recreate" && (
          <div className="space-y-4 py-4">
            <div className="flex items-start gap-3 rounded-md bg-destructive/10 p-3">
              <AlertTriangle className="h-5 w-5 text-destructive shrink-0 mt-0.5" />
              <div className="text-sm">
                <div className="font-medium text-destructive">Warning</div>
                <p className="text-muted-foreground">
                  This will delete the container and recreate it. All indexes and stored procedures
                  will be reset.
                </p>
              </div>
            </div>
            {!result && (
              <label className="flex items-center gap-3 cursor-pointer">
                <input
                  type="checkbox"
                  checked={restoreData}
                  onChange={(e) => setRestoreData(e.target.checked)}
                  className="h-4 w-4 rounded"
                  disabled={isProcessing}
                />
                <div>
                  <div className="text-sm font-medium">Restore data</div>
                  <div className="text-xs text-muted-foreground">
                    Back up all documents first, then put them back. The backup is kept if any of
                    them cannot be restored.
                  </div>
                </div>
              </label>
            )}
            {statusMessage && (
              <div className="rounded-md bg-orange-500/10 p-3 text-sm">
                <div className="flex items-center gap-2">
                  <Loader2 className="h-4 w-4 animate-spin text-orange-500" />
                  <span>{statusMessage}</span>
                </div>
                {progress && progress.total > 0 && (
                  <div className="mt-2 text-xs text-muted-foreground">
                    {progress.processed.toLocaleString()} / {progress.total.toLocaleString()} (
                    {Math.round((progress.processed / progress.total) * 100)}%)
                  </div>
                )}
              </div>
            )}
            {recreateError && (
              <div
                role="alert"
                className="select-text break-words rounded-md bg-destructive/10 p-3 text-sm text-destructive"
              >
                {recreateError}
              </div>
            )}
            {result && <ImportOutcome result={result} />}
            <DialogFooter>
              <Button
                variant="bezel"
                onClick={() => {
                  setAction(null);
                  setRecreateError(null);
                }}
                disabled={isProcessing}
              >
                {result ? "Done" : "Back"}
              </Button>
              {isProcessing && cancelJobButton}
              {!result && !recreateError && (
                <Button variant="destructive" onClick={handleRecreate} disabled={isProcessing}>
                  {isProcessing ? (
                    <>
                      <Loader2 className="h-4 w-4 animate-spin mr-2" />
                      Recreating...
                    </>
                  ) : (
                    "Recreate Container"
                  )}
                </Button>
              )}
            </DialogFooter>
          </div>
        )}

        {action === "duplicate" && (
          <div className="space-y-4 py-4">
            <p className="text-sm text-muted-foreground">
              Create a new container from <span className="font-medium">{container.container}</span>
              , preserving throughput, TTL, indexing, unique keys, and partition key configuration.
            </p>
            {!result && (
              <>
                <div className="space-y-2">
                  <label className="text-sm font-medium" htmlFor="target-container-name">
                    Target container name
                  </label>
                  <Input
                    id="target-container-name"
                    value={targetContainerName}
                    onChange={(e) => setTargetContainerName(e.target.value)}
                    placeholder={`${container.container}_copy`}
                    disabled={isProcessing}
                  />
                </div>
                <label className="flex items-center gap-3 cursor-pointer">
                  <input
                    type="checkbox"
                    checked={copyData}
                    onChange={(e) => setCopyData(e.target.checked)}
                    className="h-4 w-4 rounded"
                    disabled={isProcessing}
                  />
                  <div>
                    <div className="text-sm font-medium">Copy data</div>
                    <div className="text-xs text-muted-foreground">
                      Export source and import all documents into target
                    </div>
                  </div>
                </label>
              </>
            )}
            {statusMessage && (
              <div className="rounded-md bg-blue-500/10 p-3 text-sm">
                <div className="flex items-center gap-2">
                  <Loader2 className="h-4 w-4 animate-spin text-blue-500" />
                  <span>{statusMessage}</span>
                </div>
                {progress && progress.total > 0 && (
                  <div className="mt-2 text-xs text-muted-foreground">
                    {progress.processed.toLocaleString()} / {progress.total.toLocaleString()} (
                    {Math.round((progress.processed / progress.total) * 100)}%)
                  </div>
                )}
              </div>
            )}
            {result && <ImportOutcome result={result} />}
            <DialogFooter>
              <Button variant="bezel" onClick={() => setAction(null)} disabled={isProcessing}>
                {result ? "Done" : "Back"}
              </Button>
              {isProcessing && cancelJobButton}
              {!result && (
                <Button
                  onClick={handleDuplicate}
                  disabled={isProcessing || !targetContainerName.trim()}
                >
                  {isProcessing ? (
                    <>
                      <Loader2 className="h-4 w-4 animate-spin mr-2" />
                      Duplicating...
                    </>
                  ) : (
                    "Duplicate Container"
                  )}
                </Button>
              )}
            </DialogFooter>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
