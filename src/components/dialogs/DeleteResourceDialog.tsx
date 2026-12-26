import { AlertTriangle, Loader2 } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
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
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";

interface DeleteResourceDialogProps {
  mode: "database" | "container";
  connectionId: string;
  database: string;
  container?: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onComplete?: () => void;
}

export function DeleteResourceDialog({
  mode,
  connectionId,
  database,
  container,
  open,
  onOpenChange,
  onComplete,
}: DeleteResourceDialogProps) {
  const [confirmValue, setConfirmValue] = useState("");

  const resourceName = mode === "database" ? database : (container ?? "");

  const handleClose = (isOpen: boolean) => {
    if (!isOpen) setConfirmValue("");
    onOpenChange(isOpen);
  };

  const deleteResource = useAsyncAction(
    async () => {
      if (mode === "database") {
        await commands.deleteDatabaseResource(connectionId, database);
        return `Database "${database}" deleted`;
      }
      if (!container) {
        throw new Error("Container name is required.");
      }
      await commands.deleteContainerResource({
        connection_id: connectionId,
        database,
        container,
      });
      return `Container "${container}" deleted`;
    },
    { errorMessage: `Failed to delete ${mode}` },
  );

  const handleDelete = async () => {
    const message = await deleteResource.run();
    // A falsy result means the delete failed and the toast already fired;
    // keep the dialog open so the confirmation text is not lost.
    if (!message) return;
    toast.success(message);
    onComplete?.();
    handleClose(false);
  };

  const isConfirmed = confirmValue === resourceName;

  return (
    <Dialog open={open} onOpenChange={handleClose}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>Delete {mode === "database" ? "Database" : "Container"}</DialogTitle>
          <DialogDescription>
            {mode === "database"
              ? "This will permanently delete the database and all its containers."
              : `This will permanently delete the container from ${database}.`}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4 py-2">
          <div className="flex items-start gap-3 rounded-md bg-destructive/10 p-3">
            <AlertTriangle className="h-5 w-5 text-destructive shrink-0 mt-0.5" />
            <div className="text-sm">
              <div className="font-medium text-destructive">This action cannot be undone</div>
              <p className="text-muted-foreground mt-1">
                All data in <span className="font-mono font-medium">{resourceName}</span> will be
                permanently lost.
              </p>
            </div>
          </div>

          <div className="space-y-2">
            <p className="text-sm text-muted-foreground">
              Type <span className="font-mono font-medium">{resourceName}</span> to confirm:
            </p>
            <Input
              value={confirmValue}
              onChange={(e) => setConfirmValue(e.target.value)}
              placeholder={resourceName}
              onKeyDown={(e) =>
                e.key === "Enter" && isConfirmed && !deleteResource.isPending && handleDelete()
              }
              autoFocus
            />
          </div>
        </div>

        <DialogFooter>
          <Button
            variant="bezel"
            onClick={() => handleClose(false)}
            disabled={deleteResource.isPending}
          >
            Cancel
          </Button>
          <Button
            variant="destructive"
            onClick={handleDelete}
            disabled={!isConfirmed || deleteResource.isPending}
          >
            {deleteResource.isPending ? (
              <>
                <Loader2 className="h-4 w-4 animate-spin mr-2" />
                Deleting...
              </>
            ) : (
              "Delete"
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
