import { Loader2, Plus, X } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { ThroughputSettings } from "@/components/dialogs/ThroughputSettings";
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
import { Label } from "@/components/ui/label";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import * as commands from "@/lib/commands";
import {
  DEFAULT_THROUGHPUT_SELECTION,
  type ThroughputSelection,
  toThroughputConfig,
  validateThroughput,
} from "@/lib/throughput";
import type { ThroughputConfig } from "@/lib/types";

type PartitionKeyInput = { id: string; path: string };

function newPartitionKey(path: string): PartitionKeyInput {
  return { id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`, path };
}

interface CreateResourceDialogProps {
  mode: "database" | "container";
  connectionId: string;
  database?: string;
  open: boolean;
  onOpenChange: (open: boolean) => void;
  onComplete?: () => void;
}

export function CreateResourceDialog({
  mode,
  connectionId,
  database,
  open,
  onOpenChange,
  onComplete,
}: CreateResourceDialogProps) {
  const [name, setName] = useState("");
  const [partitionKeys, setPartitionKeys] = useState<PartitionKeyInput[]>([newPartitionKey("/id")]);
  // Provisioning is opt-in for both resource kinds: an unchecked box leaves the
  // database without shared throughput (each container provisions its own) and a
  // container on either its database's shared throughput or a serverless account.
  const [provisionThroughput, setProvisionThroughput] = useState(false);
  const [throughput, setThroughput] = useState<ThroughputSelection>(DEFAULT_THROUGHPUT_SELECTION);

  const resetForm = () => {
    setName("");
    setPartitionKeys([newPartitionKey("/id")]);
    setProvisionThroughput(false);
    setThroughput(DEFAULT_THROUGHPUT_SELECTION);
  };

  // The dialog is controlled and has no trigger of its own, so the only change
  // Radix can request is a close (escape, overlay click) — hence no open argument.
  const closeDialog = () => {
    resetForm();
    onOpenChange(false);
  };

  const updatePartitionKey = (id: string, value: string) => {
    setPartitionKeys((prev) => prev.map((pk) => (pk.id === id ? { ...pk, path: value } : pk)));
  };

  const addPartitionKey = () => {
    setPartitionKeys((prev) => [...prev, newPartitionKey("/")]);
  };

  // Only called from a button that is rendered once a second key exists, which is
  // what keeps the list from ever reaching zero paths.
  const removePartitionKey = (id: string) => {
    setPartitionKeys((prev) => prev.filter((pk) => pk.id !== id));
  };

  const buildThroughput = (): ThroughputConfig | undefined =>
    provisionThroughput ? toThroughputConfig(throughput) : undefined;

  const validate = (): string | null => {
    if (!name.trim()) return `${mode === "database" ? "Database" : "Container"} name is required`;
    if (mode === "container") {
      for (const pk of partitionKeys) {
        if (!pk.path.startsWith("/")) return `Partition key path must start with '/': ${pk.path}`;
        if (pk.path.length < 2) return "Partition key path must have a field name after '/'";
      }
    }
    if (provisionThroughput) return validateThroughput(throughput);
    return null;
  };

  const createResource = useAsyncAction(
    async () => {
      if (mode === "database") {
        await commands.createDatabase({
          connection_id: connectionId,
          database: name.trim(),
          throughput: buildThroughput(),
        });
        return `Database "${name.trim()}" created`;
      }
      if (!database) {
        throw new Error("Database name is required to create a container.");
      }
      await commands.createContainer({
        connection_id: connectionId,
        database,
        container: name.trim(),
        partition_key_paths: partitionKeys.map((pk) => pk.path),
        throughput: buildThroughput(),
      });
      return `Container "${name.trim()}" created`;
    },
    { errorMessage: `Failed to create ${mode}` },
  );

  const handleSubmit = async () => {
    const error = validate();
    if (error) {
      toast.error(error);
      return;
    }

    const message = await createResource.run();
    // On failure the hook has already reported it; keep the dialog open so the
    // user's input survives and can be corrected.
    if (!message) return;
    toast.success(message);
    onComplete?.();
    closeDialog();
  };

  return (
    <Dialog open={open} onOpenChange={closeDialog}>
      <DialogContent className="sm:max-w-md">
        <DialogHeader>
          <DialogTitle>{mode === "database" ? "New Database" : "New Container"}</DialogTitle>
          <DialogDescription>
            {mode === "database"
              ? "Create a new database in this Cosmos DB account."
              : `Create a new container in ${database}.`}
          </DialogDescription>
        </DialogHeader>

        <div className="space-y-4 py-2">
          {/* Name */}
          <div className="space-y-2">
            <Label htmlFor="resource-name">
              {mode === "database" ? "Database" : "Container"} Name
            </Label>
            <Input
              id="resource-name"
              value={name}
              onChange={(e) => setName(e.target.value)}
              placeholder={mode === "database" ? "my-database" : "my-container"}
              onKeyDown={(e) => e.key === "Enter" && !createResource.isPending && handleSubmit()}
              autoFocus
            />
          </div>

          {/* Partition Key (container only) */}
          {mode === "container" && (
            <div className="space-y-2">
              <Label>Partition Key</Label>
              {partitionKeys.map((pk) => (
                <div key={pk.id} className="flex items-center gap-2">
                  <Input
                    value={pk.path}
                    onChange={(e) => updatePartitionKey(pk.id, e.target.value)}
                    placeholder="/partitionKey"
                    className="font-mono text-sm"
                  />
                  {partitionKeys.length > 1 && (
                    <Button
                      variant="ghost"
                      size="icon"
                      className="h-8 w-8 shrink-0"
                      onClick={() => removePartitionKey(pk.id)}
                    >
                      <X className="h-3.5 w-3.5" />
                    </Button>
                  )}
                </div>
              ))}
              <Button variant="bezel" size="sm" onClick={addPartitionKey}>
                <Plus className="h-3 w-3 mr-1" />
                Add hierarchical key
              </Button>
            </div>
          )}

          {/* Throughput */}
          <div className="space-y-3">
            <div className="flex items-start gap-2">
              <input
                id="provision-throughput"
                type="checkbox"
                className="mt-0.5 size-3.5 accent-primary"
                checked={provisionThroughput}
                onChange={(e) => setProvisionThroughput(e.target.checked)}
              />
              <Label htmlFor="provision-throughput" className="leading-tight">
                {mode === "database"
                  ? "Share throughput across containers"
                  : "Provision dedicated throughput"}
              </Label>
            </div>

            {provisionThroughput && (
              <ThroughputSettings
                value={throughput}
                onChange={setThroughput}
                idPrefix="resource-throughput"
                label={mode === "database" ? "Database throughput" : "Container throughput"}
              />
            )}
          </div>
        </div>

        <DialogFooter>
          <Button variant="bezel" onClick={closeDialog} disabled={createResource.isPending}>
            Cancel
          </Button>
          <Button onClick={handleSubmit} disabled={createResource.isPending}>
            {createResource.isPending ? (
              <>
                <Loader2 className="h-4 w-4 animate-spin mr-2" />
                Creating...
              </>
            ) : (
              "Create"
            )}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  );
}
