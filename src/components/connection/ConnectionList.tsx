import { confirm } from "@tauri-apps/plugin-dialog";
import { CheckCircle, KeyRound, Loader2, Pencil, Plug, ShieldCheck, Trash2 } from "lucide-react";
import { useState } from "react";
import { toast } from "sonner";
import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { describeError } from "@/lib/errors";
import { useConnectionStore } from "@/stores/connectionStore";

export function ConnectionList() {
  const { connections, deleteConnection, testConnection, setEditingConnection } =
    useConnectionStore();
  const [testingId, setTestingId] = useState<string | null>(null);

  const handleTest = async (id: string) => {
    setTestingId(id);
    try {
      await testConnection(id);
      toast.success("Connection successful!", {
        icon: <CheckCircle className="h-4 w-4 text-cosmic-success" />,
      });
    } catch (err) {
      toast.error(describeError("Connection failed", err));
    } finally {
      setTestingId(null);
    }
  };

  const handleDelete = async (id: string) => {
    try {
      // The confirmation is inside the try on purpose: a dialog that fails to
      // open — a missing capability permission, say — used to reject here and
      // leave the click doing nothing at all, with no error anywhere.
      const approved = await confirm("Are you sure you want to delete this saved connection?", {
        title: "Delete Connection",
        kind: "warning",
        okLabel: "Yes",
        cancelLabel: "No",
      });
      if (!approved) {
        return;
      }

      await deleteConnection(id);
      toast.success("Connection deleted");
    } catch (err) {
      toast.error(describeError("Failed to delete", err));
    }
  };

  if (connections.length === 0) {
    return (
      <p className="py-4 text-center text-sm text-muted-foreground">
        No saved connections. Add one below.
      </p>
    );
  }

  return (
    <div className="space-y-1">
      {connections.map((conn) => (
        <div
          key={conn.id}
          className="flex items-center justify-between rounded-md border border-border px-3 py-2"
        >
          <div className="min-w-0 flex-1">
            <div className="flex items-center gap-2">
              <p className="truncate text-sm font-medium">{conn.name}</p>
              {conn.auth_mode === "entra_id" && (
                <Badge
                  variant="outline"
                  className="border-sky-500/30 bg-sky-500/5 text-[10px] text-sky-700 dark:text-sky-300"
                  title="Authenticates with your Azure CLI identity via Microsoft Entra ID RBAC. No account key is stored."
                >
                  <ShieldCheck className="h-3 w-3" />
                  RBAC
                </Badge>
              )}
              {conn.decryption_profile && (
                <Badge
                  variant="outline"
                  className="border-emerald-500/30 bg-emerald-500/5 text-[10px] text-emerald-700 dark:text-emerald-300"
                  title={`Azure CLI Key Vault key: ${conn.decryption_profile.key_vault_key_id}`}
                >
                  <KeyRound className="h-3 w-3" />
                  AE
                </Badge>
              )}
            </div>
            <p className="truncate text-xs text-muted-foreground">{conn.endpoint}</p>
          </div>
          <div className="ml-2 flex items-center gap-1">
            <Button
              variant="ghost"
              size="icon"
              className="h-7 w-7"
              onClick={() => handleTest(conn.id)}
              disabled={testingId === conn.id}
              title="Test Connection"
            >
              {testingId === conn.id ? (
                <Loader2 className="h-3.5 w-3.5 animate-spin" />
              ) : (
                <Plug className="h-3.5 w-3.5" />
              )}
            </Button>
            <Button
              variant="ghost"
              size="icon"
              className="h-7 w-7"
              onClick={() => setEditingConnection(conn)}
              title="Edit"
            >
              <Pencil className="h-3.5 w-3.5" />
            </Button>
            <Button
              variant="ghost"
              size="icon"
              className="h-7 w-7 text-destructive hover:text-destructive"
              onClick={() => handleDelete(conn.id)}
              title="Delete"
            >
              <Trash2 className="h-3.5 w-3.5" />
            </Button>
          </div>
        </div>
      ))}
    </div>
  );
}
