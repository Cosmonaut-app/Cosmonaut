import Editor from "@monaco-editor/react";
import {
  AlertTriangle,
  KeyRound,
  Loader2,
  Lock,
  RotateCcw,
  Save,
  ShieldAlert,
  ShieldCheck,
  Trash2,
} from "lucide-react";
import { useTheme } from "next-themes";
import { useState } from "react";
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
import { useDecryptedPreview } from "@/hooks/useDecryptedPreview";
import { defineEditorThemes, editorThemeFor } from "@/lib/monacoTheme";
import { useConnectionStore } from "@/stores/connectionStore";
import { extractPartitionKeyValue, useQueryStore } from "@/stores/queryStore";

function documentHasPath(value: unknown, segments: string[]): boolean {
  if (segments.length === 0) return value !== undefined;
  if (Array.isArray(value)) {
    return value.some((entry) => documentHasPath(entry, segments));
  }
  if (!value || typeof value !== "object") return false;
  const [head, ...tail] = segments;
  return documentHasPath((value as Record<string, unknown>)[head], tail);
}

export function DocumentViewer() {
  const { tabs, activeTabId, updateTab, saveDocument, deleteDocument } = useQueryStore();
  const connections = useConnectionStore((s) => s.connections);
  const activeTab = tabs.find((t) => t.id === activeTabId);
  const activeConnection = connections.find(
    (connection) => connection.id === activeTab?.connectionId,
  );
  const decryptionProfile = activeConnection?.decryption_profile ?? null;
  const originalDoc =
    activeTab && activeTab.selectedDocumentIndex !== null && activeTab.result
      ? (activeTab.result.documents[activeTab.selectedDocumentIndex] as Record<string, unknown>)
      : null;
  const [showDeleteDialog, setShowDeleteDialog] = useState(false);
  const { resolvedTheme } = useTheme();
  const editorTheme = editorThemeFor(resolvedTheme);

  const docId = typeof originalDoc?.id === "string" ? originalDoc.id : "";
  const pkPath = activeTab?.partitionKeyPaths[0] ?? "";
  const documentPkValue = originalDoc ? extractPartitionKeyValue(originalDoc, pkPath) : "";
  const isPartitionKeyMissing = !documentPkValue;
  const encryptedPaths = activeTab?.clientEncryptionPolicy?.included_paths ?? [];
  const matchingEncryptedPaths = encryptedPaths.filter((item) =>
    originalDoc ? documentHasPath(originalDoc, item.path.split("/").filter(Boolean)) : false,
  );
  const isEncryptedContainer = encryptedPaths.length > 0;

  const {
    preview: decryptedPreview,
    status: previewStatus,
    error: previewError,
    mode: previewMode,
    setMode: setPreviewMode,
  } = useDecryptedPreview(
    activeTab && originalDoc
      ? {
          connectionId: activeTab.connectionId,
          database: activeTab.database,
          container: activeTab.container,
          documentId: docId,
          partitionKeyValue: documentPkValue,
          isEncryptedContainer,
          hasDecryptionProfile: Boolean(decryptionProfile),
        }
      : null,
  );

  const updateAction = useAsyncAction(
    async () => {
      if (!activeTab) return null;
      await saveDocument(activeTab.id);
      return true;
    },
    { errorMessage: "Failed to update", successMessage: "Document updated" },
  );

  const deleteAction = useAsyncAction(
    async () => {
      if (!activeTab) return null;
      await deleteDocument(activeTab.id, docId, documentPkValue);
      return true;
    },
    { errorMessage: "Failed to delete", successMessage: "Document deleted" },
  );

  if (!activeTab || !originalDoc) {
    return (
      <div className="flex h-full items-center justify-center text-sm text-muted-foreground">
        Select a row to view document
      </div>
    );
  }

  const displayDocument =
    isEncryptedContainer && previewMode === "decrypted" && decryptedPreview
      ? decryptedPreview.document
      : originalDoc;
  const editorValue = isEncryptedContainer
    ? JSON.stringify(displayDocument, null, 2)
    : (activeTab.editedDocument ?? "");
  const hasPreviewToggle = Boolean(decryptedPreview && decryptedPreview.decrypted_paths.length > 0);
  const hasPartialPreview = Boolean(decryptedPreview && decryptedPreview.skipped_paths.length > 0);

  // Detect whether the editor content has changed from the original
  const hasChanges =
    activeTab.editedDocument !== null &&
    activeTab.editedDocument !== JSON.stringify(originalDoc, null, 2);

  const handleUpdate = () => {
    void updateAction.run();
  };

  const handleDelete = () => {
    setShowDeleteDialog(false);
    void deleteAction.run();
  };

  const handleRevert = () => {
    updateTab(activeTab.id, {
      editedDocument: JSON.stringify(originalDoc, null, 2),
    });
  };

  return (
    <div className="flex h-full flex-col">
      <div className="flex items-center gap-2 border-b border-border px-3 py-1.5 bg-muted/40">
        <span className="text-xs text-muted-foreground">
          Document: <span className="text-foreground">{docId}</span>
          {hasChanges && <span className="ml-1.5 text-yellow-500">*modified</span>}
        </span>
        {isEncryptedContainer && (
          <>
            <Badge
              variant="outline"
              className="border-amber-500/30 bg-amber-500/5 text-[10px] text-amber-700 dark:text-amber-300"
              title={
                previewMode === "decrypted"
                  ? "Viewing a point-read decrypted preview. Raw query results still contain ciphertext."
                  : "The current query result payload still contains ciphertext."
              }
            >
              {previewMode === "decrypted" ? (
                <ShieldCheck className="h-3 w-3" />
              ) : (
                <Lock className="h-3 w-3" />
              )}
              {previewMode === "decrypted" ? "Decrypted Preview" : "Ciphertext"}
            </Badge>
            {previewStatus === "loading" && (
              <Badge
                variant="outline"
                className="border-sky-500/30 bg-sky-500/5 text-[10px] text-sky-700 dark:text-sky-300"
                title="Fetching a point-read and decrypting it through Azure CLI + Key Vault."
              >
                <Loader2 className="h-3 w-3 animate-spin" />
                Decrypting
              </Badge>
            )}
            {previewStatus === "error" && (
              <Badge
                variant="outline"
                className="border-red-500/30 bg-red-500/5 text-[10px] text-red-700 dark:text-red-300"
                title={previewError ?? undefined}
              >
                <AlertTriangle className="h-3 w-3" />
                Decrypt Failed
              </Badge>
            )}
            {decryptionProfile ? (
              <Badge
                variant="outline"
                className="border-emerald-500/30 bg-emerald-500/5 text-[10px] text-emerald-700 dark:text-emerald-300"
                title={decryptionProfile.key_vault_key_id}
              >
                <KeyRound className="h-3 w-3" />
                Azure CLI Key
              </Badge>
            ) : (
              <Badge
                variant="outline"
                className="border-border bg-background/70 text-[10px] text-muted-foreground"
                title="Add a Key Vault key on the connection to configure decrypt preview."
              >
                <ShieldAlert className="h-3 w-3" />
                No Decrypt Key
              </Badge>
            )}
          </>
        )}
        <div className="ml-auto flex items-center gap-1">
          {hasPreviewToggle && (
            <div className="mr-1 flex items-center gap-1 rounded-md border border-border/70 bg-background/70 p-0.5">
              <Button
                variant={previewMode === "raw" ? "secondary" : "ghost"}
                size="sm"
                className="gap-1"
                onClick={() => setPreviewMode("raw")}
              >
                <Lock className="h-3 w-3" />
                Raw
              </Button>
              <Button
                variant={previewMode === "decrypted" ? "secondary" : "ghost"}
                size="sm"
                className="gap-1"
                onClick={() => setPreviewMode("decrypted")}
              >
                <ShieldCheck className="h-3 w-3" />
                Decrypted
              </Button>
            </div>
          )}
          <Button
            variant="ghost"
            size="sm"
            className="h-6 gap-1 text-xs"
            onClick={handleRevert}
            disabled={!hasChanges || isEncryptedContainer}
            title={
              isEncryptedContainer ? "Encrypted containers are read-only in Cosmonaut." : undefined
            }
          >
            <RotateCcw className="h-3 w-3" />
            Revert
          </Button>
          <Button
            variant="ghost"
            size="sm"
            className="h-6 gap-1 text-xs"
            onClick={handleUpdate}
            disabled={
              updateAction.isPending || isPartitionKeyMissing || !hasChanges || isEncryptedContainer
            }
            title={
              isEncryptedContainer
                ? "Cosmonaut can't safely rewrite encrypted documents from the current backend."
                : isPartitionKeyMissing
                  ? "Cannot resolve partition key from document."
                  : !hasChanges
                    ? "No changes to save."
                    : undefined
            }
          >
            {updateAction.isPending ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : (
              <Save className="h-3 w-3" />
            )}
            Update
          </Button>
          <Button
            variant="ghost"
            size="sm"
            className="h-6 gap-1 text-xs text-destructive hover:text-destructive"
            onClick={() => setShowDeleteDialog(true)}
            disabled={deleteAction.isPending || isPartitionKeyMissing}
            title={
              isPartitionKeyMissing ? "Cannot resolve partition key from document." : undefined
            }
          >
            {deleteAction.isPending ? (
              <Loader2 className="h-3 w-3 animate-spin" />
            ) : (
              <Trash2 className="h-3 w-3" />
            )}
            Delete
          </Button>
        </div>
      </div>
      {isEncryptedContainer && (
        <div className="border-b border-amber-500/20 bg-amber-500/5 px-3 py-2">
          <div className="flex flex-wrap items-center gap-2 text-xs">
            <span className="inline-flex items-center gap-1 font-medium text-amber-700 dark:text-amber-300">
              <Lock className="h-3.5 w-3.5" />
              Read-only encrypted document
            </span>
            {previewMode === "decrypted" && decryptedPreview ? (
              <span className="inline-flex items-center gap-1 font-medium text-emerald-700 dark:text-emerald-300">
                <ShieldCheck className="h-3.5 w-3.5" />
                {decryptedPreview.decrypted_paths.length === 1
                  ? "1 encrypted path decrypted"
                  : `${decryptedPreview.decrypted_paths.length} encrypted paths decrypted`}
              </span>
            ) : decryptionProfile ? (
              <span className="inline-flex items-center gap-1 font-medium text-emerald-700 dark:text-emerald-300">
                <ShieldCheck className="h-3.5 w-3.5" />
                Azure CLI Key Vault key configured
              </span>
            ) : (
              <span className="inline-flex items-center gap-1 font-medium text-muted-foreground">
                <ShieldAlert className="h-3.5 w-3.5" />
                No decrypt profile configured on this connection
              </span>
            )}
            {matchingEncryptedPaths.map((item) => (
              <Badge
                key={item.path}
                variant="outline"
                className="border-amber-500/30 bg-background/70 font-mono text-[10px]"
                title={`${item.encryption_type} via ${item.client_encryption_key_id}`}
              >
                {item.path}
              </Badge>
            ))}
            {matchingEncryptedPaths.length === 0 && (
              <span className="text-muted-foreground">
                The container declares encrypted paths, but this projection does not expose them
                directly.
              </span>
            )}
            {previewStatus === "loading" && (
              <span className="text-muted-foreground">
                Cosmonaut is point-reading this document and asking Azure Key Vault to unwrap the
                matching data encryption key.
              </span>
            )}
            {previewStatus === "error" && previewError && (
              <span className="inline-flex items-center gap-1 text-red-700 dark:text-red-300">
                <AlertTriangle className="h-3.5 w-3.5" />
                {previewError}
              </span>
            )}
            {previewStatus === "ready" &&
              decryptedPreview &&
              decryptedPreview.decrypted_paths.length > 0 && (
                <span className="text-muted-foreground">
                  Raw query results remain unchanged. The editor is showing a decrypted point-read
                  preview.
                </span>
              )}
            {previewStatus === "ready" &&
              decryptedPreview &&
              decryptedPreview.decrypted_paths.length === 0 &&
              decryptedPreview.skipped_paths.length === 0 && (
                <span className="text-muted-foreground">
                  This container has encrypted paths, but none of them were present on the selected
                  document.
                </span>
              )}
            {hasPartialPreview && decryptedPreview && (
              <span className="inline-flex items-center gap-1 text-amber-700 dark:text-amber-300">
                <AlertTriangle className="h-3.5 w-3.5" />
                {decryptedPreview.skipped_paths.length === 1
                  ? "1 encrypted path still uses a different Key Vault key"
                  : `${decryptedPreview.skipped_paths.length} encrypted paths still use different Key Vault keys`}
              </span>
            )}
            {previewStatus === "idle" && (
              <span className="text-muted-foreground">
                {decryptionProfile
                  ? "Cosmonaut can request a decrypted point-read preview when the selected row includes id and partition key values."
                  : "Add a Key Vault key to the connection to enable decrypted point-read preview through Azure CLI."}
              </span>
            )}
            {decryptionProfile && (
              <span className="font-mono text-[10px] text-muted-foreground">
                {decryptionProfile.key_vault_key_id}
              </span>
            )}
          </div>
        </div>
      )}
      <div className="flex-1 overflow-hidden">
        <Editor
          height="100%"
          language="json"
          theme={editorTheme}
          // Registers the themes: this editor can be the first one mounted, and
          // Monaco silently falls back to `vs` for a theme it has not seen.
          beforeMount={defineEditorThemes}
          value={editorValue}
          onChange={(value) => updateTab(activeTab.id, { editedDocument: value ?? "" })}
          options={{
            readOnly: isEncryptedContainer,
            minimap: { enabled: false },
            fontSize: 13,
            lineNumbers: "on",
            scrollBeyondLastLine: false,
            wordWrap: "on",
            automaticLayout: true,
            tabSize: 2,
            padding: { top: 8 },
            scrollbar: {
              verticalScrollbarSize: 10,
              horizontalScrollbarSize: 10,
            },
          }}
        />
      </div>

      {/* Delete confirmation dialog */}
      <Dialog open={showDeleteDialog} onOpenChange={setShowDeleteDialog}>
        <DialogContent className="sm:max-w-md">
          <DialogHeader>
            <DialogTitle className="flex items-center gap-2">
              <AlertTriangle className="h-5 w-5 text-destructive" />
              Delete Document
            </DialogTitle>
            <DialogDescription>
              Are you sure you want to permanently delete document{" "}
              <span className="font-medium text-foreground">{docId}</span>? This action cannot be
              undone.
            </DialogDescription>
          </DialogHeader>
          <DialogFooter className="gap-2 sm:gap-0">
            <Button variant="ghost" onClick={() => setShowDeleteDialog(false)}>
              Cancel
            </Button>
            <Button variant="destructive" onClick={handleDelete}>
              Delete
            </Button>
          </DialogFooter>
        </DialogContent>
      </Dialog>
    </div>
  );
}
