import {
  Activity,
  Box,
  Database,
  Download,
  LayoutDashboard,
  Lock,
  Plug,
  Plus,
  Settings2,
  Trash2,
} from "lucide-react";
import { useState } from "react";
import { AccountDashboardDialog } from "@/components/dialogs/AccountDashboardDialog";
import { ContainerActionsDialog } from "@/components/dialogs/ContainerActionsDialog";
import { ContainerSettingsDialog } from "@/components/dialogs/ContainerSettingsDialog";
import { CreateResourceDialog } from "@/components/dialogs/CreateResourceDialog";
import { DatabaseConfigurationDialog } from "@/components/dialogs/DatabaseConfigurationDialog";
import { DeleteResourceDialog } from "@/components/dialogs/DeleteResourceDialog";
import { UsageMetricsDialog } from "@/components/dialogs/UsageMetricsDialog";
import { Badge } from "@/components/ui/badge";
import {
  ContextMenu,
  ContextMenuContent,
  ContextMenuItem,
  ContextMenuSeparator,
  ContextMenuTrigger,
} from "@/components/ui/context-menu";
import { useAsyncAction } from "@/hooks/useAsyncAction";
import type { ConnectionInfo, ContainerIdentifier, ContainerInfo, LoadAction } from "@/lib/types";
import { useExplorerStore } from "@/stores/explorerStore";
import { useQueryStore } from "@/stores/queryStore";
import { TreeNode } from "./TreeNode";

interface DatabaseTreeProps {
  connection: ConnectionInfo;
  isActive: boolean;
  onConnect: () => void;
}

type CreateDialogState = { mode: "database" } | { mode: "container"; database: string } | null;

type DeleteDialogState =
  | { mode: "database"; database: string }
  | { mode: "container"; database: string; container: string }
  | null;

type UsageDialogState = {
  database: string;
  container?: string;
  /** Carried so the advisor's "recreate" action can open the container actions dialog. */
  partitionKeyPaths?: string[];
} | null;

export function DatabaseTree({ connection, isActive, onConnect }: DatabaseTreeProps) {
  const { databases, toggleDatabase, selectContainer, refresh } = useExplorerStore();
  const { openTab } = useQueryStore();
  const dbNodes = databases[connection.id] || [];
  const [selectedContainer, setSelectedContainer] = useState<
    (ContainerIdentifier & { partitionKeyPaths: string[] }) | null
  >(null);
  const [createDialog, setCreateDialog] = useState<CreateDialogState>(null);
  const [deleteDialog, setDeleteDialog] = useState<DeleteDialogState>(null);
  const [configurationDatabase, setConfigurationDatabase] = useState<string | null>(null);
  const [usageDialog, setUsageDialog] = useState<UsageDialogState>(null);
  const [showDashboard, setShowDashboard] = useState(false);
  const [settingsContainer, setSettingsContainer] = useState<ContainerIdentifier | null>(null);

  const handleContainerDoubleClick = (database: string, container: ContainerInfo) => {
    selectContainer(connection.id, database, container.id, container.partition_key_paths);
    openTab({
      connectionId: connection.id,
      database,
      container: container.id,
      partitionKeyPaths: container.partition_key_paths,
      clientEncryptionPolicy: container.client_encryption_policy,
    });
  };

  const toggleDb = useAsyncAction(
    (databaseId: string) => toggleDatabase(connection.id, databaseId),
    { errorMessage: "Failed to expand database" },
  );

  const handleToggleDb = (databaseId: string) => {
    void toggleDb.run(databaseId);
  };

  const handleContainerAction = (database: string, container: ContainerInfo) => {
    setSelectedContainer({
      connection_id: connection.id,
      database,
      container: container.id,
      partitionKeyPaths: container.partition_key_paths,
    });
  };

  const handleActionComplete = () => {
    refresh(connection.id);
  };

  /**
   * Hands a load advisor finding to the screen that resolves it.
   *
   * Only the two actions the app can actually perform are handled; the panel is
   * told which those are, so it never renders a button that leads nowhere.
   */
  const handleAdvisorAction = (action: LoadAction) => {
    if (!usageDialog?.container) return;
    const target = {
      connection_id: connection.id,
      database: usageDialog.database,
      container: usageDialog.container,
    };

    if (action === "indexing_policy") {
      setUsageDialog(null);
      setSettingsContainer(target);
      return;
    }
    if (action === "partition_key") {
      setUsageDialog(null);
      setSelectedContainer({
        ...target,
        partitionKeyPaths: usageDialog.partitionKeyPaths ?? [],
      });
    }
  };

  return (
    <>
      <div className="mx-2 mb-0.5">
        <ContextMenu>
          <ContextMenuTrigger asChild>
            <div>
              <TreeNode
                icon={
                  <span className="relative flex h-3.5 w-3.5 items-center justify-center">
                    <Plug
                      className={`h-3.5 w-3.5 ${
                        isActive ? "text-cosmic-success" : "text-muted-foreground"
                      }`}
                    />
                    {isActive && (
                      <span className="absolute -right-0.5 -top-0.5 h-1.5 w-1.5 rounded-full bg-cosmic-success ring-2 ring-sidebar" />
                    )}
                  </span>
                }
                label={connection.name}
                sublabel={isActive ? undefined : "Click to connect"}
                trailing={
                  connection.decryption_profile ? (
                    <Badge
                      variant="outline"
                      className="gap-1 border-amber-500/30 bg-amber-500/10 text-[9px] px-1 text-amber-700 dark:text-amber-300"
                      title="Always Encrypted enabled"
                    >
                      <Lock className="h-2.5 w-2.5" />
                      AE
                    </Badge>
                  ) : undefined
                }
                isExpandable={isActive && dbNodes.length > 0}
                isExpanded={isActive}
                onClick={!isActive ? onConnect : undefined}
                level={0}
                highlight={isActive}
              >
                {isActive &&
                  dbNodes.map((dbNode) => (
                    <ContextMenu key={dbNode.info.id}>
                      <ContextMenuTrigger asChild>
                        <div>
                          <TreeNode
                            icon={<Database className="h-3.5 w-3.5 text-cosmic-cyan" />}
                            label={dbNode.info.id}
                            isExpandable
                            isExpanded={dbNode.isExpanded}
                            isLoading={dbNode.isLoading}
                            onClick={() => handleToggleDb(dbNode.info.id)}
                            level={1}
                          >
                            {dbNode.isExpanded &&
                              dbNode.containers.map((container) => (
                                <ContextMenu key={container.id}>
                                  <ContextMenuTrigger asChild>
                                    <div>
                                      <TreeNode
                                        icon={<Box className="h-3.5 w-3.5 text-cosmic-violet" />}
                                        label={container.id}
                                        trailing={
                                          <span className="flex items-center gap-1">
                                            {container.client_encryption_policy && (
                                              <Lock className="h-2.5 w-2.5 shrink-0 text-amber-500/80" />
                                            )}
                                            <span className="truncate max-w-[130px]">
                                              {container.partition_key_paths.join(", ")}
                                            </span>
                                          </span>
                                        }
                                        level={2}
                                        onDoubleClick={() =>
                                          handleContainerDoubleClick(dbNode.info.id, container)
                                        }
                                      />
                                    </div>
                                  </ContextMenuTrigger>
                                  <ContextMenuContent>
                                    <ContextMenuItem
                                      onClick={() =>
                                        handleContainerDoubleClick(dbNode.info.id, container)
                                      }
                                    >
                                      Open Query Tab
                                    </ContextMenuItem>
                                    <ContextMenuSeparator />
                                    <ContextMenuItem
                                      onClick={() =>
                                        handleContainerAction(dbNode.info.id, container)
                                      }
                                    >
                                      <Download className="h-4 w-4 mr-2" />
                                      Export / Import / Recreate...
                                    </ContextMenuItem>
                                    <ContextMenuItem
                                      onClick={() =>
                                        setSettingsContainer({
                                          connection_id: connection.id,
                                          database: dbNode.info.id,
                                          container: container.id,
                                        })
                                      }
                                    >
                                      <Settings2 className="h-4 w-4 mr-2" />
                                      Container Settings...
                                    </ContextMenuItem>
                                    <ContextMenuItem
                                      onClick={() =>
                                        setUsageDialog({
                                          database: dbNode.info.id,
                                          container: container.id,
                                          partitionKeyPaths: container.partition_key_paths,
                                        })
                                      }
                                    >
                                      <Activity className="h-4 w-4 mr-2" />
                                      View Usage...
                                    </ContextMenuItem>
                                    <ContextMenuSeparator />
                                    <ContextMenuItem
                                      className="text-destructive focus:text-destructive"
                                      onClick={() =>
                                        setDeleteDialog({
                                          mode: "container",
                                          database: dbNode.info.id,
                                          container: container.id,
                                        })
                                      }
                                    >
                                      <Trash2 className="h-4 w-4 mr-2" />
                                      Delete Container...
                                    </ContextMenuItem>
                                  </ContextMenuContent>
                                </ContextMenu>
                              ))}
                          </TreeNode>
                        </div>
                      </ContextMenuTrigger>
                      <ContextMenuContent>
                        <ContextMenuItem onClick={() => setConfigurationDatabase(dbNode.info.id)}>
                          <Settings2 className="h-4 w-4 mr-2" />
                          Review Configuration...
                        </ContextMenuItem>
                        <ContextMenuItem
                          onClick={() => setUsageDialog({ database: dbNode.info.id })}
                        >
                          <Activity className="h-4 w-4 mr-2" />
                          View Usage...
                        </ContextMenuItem>
                        <ContextMenuSeparator />
                        <ContextMenuItem
                          onClick={() =>
                            setCreateDialog({ mode: "container", database: dbNode.info.id })
                          }
                        >
                          <Plus className="h-4 w-4 mr-2" />
                          New Container...
                        </ContextMenuItem>
                        <ContextMenuSeparator />
                        <ContextMenuItem
                          className="text-destructive focus:text-destructive"
                          onClick={() =>
                            setDeleteDialog({ mode: "database", database: dbNode.info.id })
                          }
                        >
                          <Trash2 className="h-4 w-4 mr-2" />
                          Delete Database...
                        </ContextMenuItem>
                      </ContextMenuContent>
                    </ContextMenu>
                  ))}
              </TreeNode>
            </div>
          </ContextMenuTrigger>
          {isActive && (
            <ContextMenuContent>
              <ContextMenuItem onClick={() => setCreateDialog({ mode: "database" })}>
                <Plus className="h-4 w-4 mr-2" />
                New Database...
              </ContextMenuItem>
              <ContextMenuSeparator />
              <ContextMenuItem onClick={() => setShowDashboard(true)}>
                <LayoutDashboard className="h-4 w-4 mr-2" />
                Account Dashboard...
              </ContextMenuItem>
            </ContextMenuContent>
          )}
        </ContextMenu>
      </div>

      {showDashboard && (
        <AccountDashboardDialog
          open={showDashboard}
          onOpenChange={setShowDashboard}
          connectionId={connection.id}
          connectionName={connection.name}
        />
      )}

      {selectedContainer && (
        <ContainerActionsDialog
          open={!!selectedContainer}
          onOpenChange={(open) => !open && setSelectedContainer(null)}
          container={selectedContainer}
          onComplete={handleActionComplete}
        />
      )}

      {settingsContainer && (
        <ContainerSettingsDialog
          open={!!settingsContainer}
          onOpenChange={(open) => !open && setSettingsContainer(null)}
          container={settingsContainer}
          onComplete={handleActionComplete}
        />
      )}

      {createDialog && (
        <CreateResourceDialog
          mode={createDialog.mode}
          connectionId={connection.id}
          database={createDialog.mode === "container" ? createDialog.database : undefined}
          open={!!createDialog}
          onOpenChange={(open) => !open && setCreateDialog(null)}
          onComplete={handleActionComplete}
        />
      )}

      {deleteDialog && (
        <DeleteResourceDialog
          mode={deleteDialog.mode}
          connectionId={connection.id}
          database={deleteDialog.database}
          container={deleteDialog.mode === "container" ? deleteDialog.container : undefined}
          open={!!deleteDialog}
          onOpenChange={(open) => !open && setDeleteDialog(null)}
          onComplete={handleActionComplete}
        />
      )}

      {configurationDatabase && (
        <DatabaseConfigurationDialog
          open={!!configurationDatabase}
          onOpenChange={(open) => !open && setConfigurationDatabase(null)}
          connectionId={connection.id}
          database={configurationDatabase}
        />
      )}

      {usageDialog && (
        <UsageMetricsDialog
          open={!!usageDialog}
          onOpenChange={(open) => !open && setUsageDialog(null)}
          connectionId={connection.id}
          database={usageDialog.database}
          container={usageDialog.container}
          supportedActions={
            usageDialog.container ? (["indexing_policy", "partition_key"] as LoadAction[]) : []
          }
          onAction={handleAdvisorAction}
        />
      )}
    </>
  );
}
