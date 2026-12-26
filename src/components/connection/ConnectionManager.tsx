import { ChevronDown, ChevronUp } from "lucide-react";
import { useState } from "react";
import { Button } from "@/components/ui/button";
import { Collapsible, CollapsibleContent, CollapsibleTrigger } from "@/components/ui/collapsible";
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogHeader,
  DialogTitle,
} from "@/components/ui/dialog";
import { useConnectionStore } from "@/stores/connectionStore";
import { ConnectionForm } from "./ConnectionForm";
import { ConnectionList } from "./ConnectionList";

export function ConnectionManager() {
  const { showManager, setShowManager, editingConnection, setEditingConnection } =
    useConnectionStore();
  const [connectionsOpen, setConnectionsOpen] = useState(true);

  const handleClose = () => {
    setShowManager(false);
    setEditingConnection(null);
  };

  return (
    <Dialog open={showManager} onOpenChange={(open) => !open && handleClose()}>
      <DialogContent className="flex h-[86vh] max-h-[86vh] max-w-[96vw] flex-col overflow-hidden p-0 sm:max-w-4xl">
        <DialogHeader className="border-b border-border px-6 py-5">
          <DialogTitle>{editingConnection ? "Edit Connection" : "Connection Manager"}</DialogTitle>
          <DialogDescription>
            Manage saved Cosmos DB connections and quickly add a new one.
          </DialogDescription>
        </DialogHeader>

        {editingConnection !== null ? (
          <div className="min-h-0 overflow-y-auto px-6 py-5">
            <ConnectionForm
              connection={editingConnection}
              onDone={() => setEditingConnection(null)}
            />
          </div>
        ) : (
          <div className="min-h-0 flex-1 overflow-y-auto px-6 py-5">
            <div className="mx-auto w-full max-w-3xl space-y-4">
              <section className="rounded-lg border border-border bg-card p-4">
                <h3 className="mb-3 text-sm font-semibold tracking-tight">Add New Connection</h3>
                <ConnectionForm
                  onDone={(result) => {
                    if (result === "saved") {
                      handleClose();
                    }
                  }}
                />
              </section>

              <Collapsible
                open={connectionsOpen}
                onOpenChange={setConnectionsOpen}
                className="rounded-lg border border-border bg-card"
              >
                <CollapsibleTrigger asChild>
                  <Button
                    type="button"
                    variant="ghost"
                    className="flex h-12 w-full items-center justify-between rounded-none px-4"
                  >
                    <span className="text-sm font-semibold tracking-tight">
                      Existing Connections
                    </span>
                    {connectionsOpen ? (
                      <ChevronUp className="h-4 w-4" />
                    ) : (
                      <ChevronDown className="h-4 w-4" />
                    )}
                  </Button>
                </CollapsibleTrigger>
                <CollapsibleContent>
                  <div className="max-h-[34vh] overflow-y-auto border-t border-border px-4 py-3">
                    <ConnectionList />
                  </div>
                </CollapsibleContent>
              </Collapsible>
            </div>
          </div>
        )}
      </DialogContent>
    </Dialog>
  );
}
