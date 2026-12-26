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

export type SavedQueryActionType = "delete" | "rename";

const COPY: Record<SavedQueryActionType, { title: string; confirmLabel: string }> = {
  delete: { title: "Delete Query", confirmLabel: "Delete" },
  rename: { title: "Rename Query", confirmLabel: "Rename" },
};

type SavedQueryActionDialogProps = {
  /** The pending action, or null when no dialog should be shown. */
  action: { type: SavedQueryActionType; queryName: string } | null;
  /** Current value of the rename field; ignored for other action types. */
  renameValue: string;
  onRenameChange: (value: string) => void;
  onConfirm: () => void;
  onCancel: () => void;
};

/**
 * Confirmation dialog shared by the delete and rename actions on a saved query.
 *
 * The actions previously shared one inline block riddled with
 * `action?.type === ...` branches. Driving the copy from a lookup keeps the
 * markup single-purpose and makes adding another action a one-line change.
 */
export function SavedQueryActionDialog({
  action,
  renameValue,
  onRenameChange,
  onConfirm,
  onCancel,
}: SavedQueryActionDialogProps) {
  const copy = action ? COPY[action.type] : null;

  return (
    <Dialog open={action !== null} onOpenChange={(open) => !open && onCancel()}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{copy?.title}</DialogTitle>
          <DialogDescription>
            {action?.type === "delete" && (
              <>
                Delete "<span className="font-medium">{action.queryName}</span>"?
              </>
            )}
            {action?.type === "rename" && "Enter a new name for this query."}
          </DialogDescription>
        </DialogHeader>

        {action?.type === "rename" && (
          <Input
            value={renameValue}
            onChange={(event) => onRenameChange(event.target.value)}
            placeholder="Query name"
            onKeyDown={(event) => event.key === "Enter" && onConfirm()}
            autoFocus
          />
        )}

        <DialogFooter>
          <Button variant="bezel" size="sm" onClick={onCancel}>
            Cancel
          </Button>
          <Button
            size="sm"
            variant={action?.type === "delete" ? "destructive" : "default"}
            onClick={onConfirm}
          >
            {copy?.confirmLabel}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
