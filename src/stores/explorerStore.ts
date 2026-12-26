import { create } from "zustand";
import * as commands from "@/lib/commands";
import { sortResourcesById } from "@/lib/resourceOrder";
import type { ContainerInfo, DatabaseInfo } from "@/lib/types";

interface DatabaseNode {
  info: DatabaseInfo;
  isExpanded: boolean;
  isLoading: boolean;
  containers: ContainerInfo[];
}

interface ExplorerState {
  databases: Record<string, DatabaseNode[]>; // keyed by connectionId
  isLoading: boolean;
  selectedContainer: {
    connectionId: string;
    database: string;
    container: string;
    partitionKeyPaths: string[];
  } | null;

  loadDatabases: (connectionId: string) => Promise<void>;
  toggleDatabase: (connectionId: string, databaseId: string) => Promise<void>;
  selectContainer: (
    connectionId: string,
    database: string,
    container: string,
    partitionKeyPaths: string[],
  ) => void;
  clearSelection: () => void;
  refresh: (connectionId: string) => Promise<void>;
}

export const useExplorerStore = create<ExplorerState>((set, get) => ({
  databases: {},
  isLoading: false,
  selectedContainer: null,

  loadDatabases: async (connectionId) => {
    set({ isLoading: true });
    try {
      const dbs = await commands.listDatabases(connectionId);
      set((state) => ({
        databases: {
          ...state.databases,
          [connectionId]: dbs.map((db) => ({
            info: db,
            isExpanded: false,
            isLoading: false,
            containers: [],
          })),
        },
      }));
    } finally {
      set({ isLoading: false });
    }
  },

  toggleDatabase: async (connectionId, databaseId) => {
    const state = get();
    const dbNodes = state.databases[connectionId];
    if (!dbNodes) return;

    const nodeIndex = dbNodes.findIndex((n) => n.info.id === databaseId);
    if (nodeIndex === -1) return;
    const node = dbNodes[nodeIndex];

    if (node.isExpanded) {
      // Collapse
      const updated = [...dbNodes];
      updated[nodeIndex] = { ...node, isExpanded: false };
      set((s) => ({
        databases: { ...s.databases, [connectionId]: updated },
      }));
      return;
    }

    // Expand and load containers if not yet loaded
    if (node.containers.length === 0) {
      const updated = [...dbNodes];
      updated[nodeIndex] = { ...node, isLoading: true, isExpanded: true };
      set((s) => ({
        databases: { ...s.databases, [connectionId]: updated },
      }));

      try {
        const containers = sortResourcesById(
          await commands.listContainers(connectionId, databaseId),
        );
        const freshState = get();
        const freshNodes = [...(freshState.databases[connectionId] || [])];
        const freshIdx = freshNodes.findIndex((n) => n.info.id === databaseId);
        if (freshIdx !== -1) {
          freshNodes[freshIdx] = {
            ...freshNodes[freshIdx],
            isExpanded: true,
            isLoading: false,
            containers,
          };
          set((s) => ({
            databases: { ...s.databases, [connectionId]: freshNodes },
          }));
        }
      } catch {
        const freshState = get();
        const freshNodes = [...(freshState.databases[connectionId] || [])];
        const freshIdx = freshNodes.findIndex((n) => n.info.id === databaseId);
        if (freshIdx !== -1) {
          freshNodes[freshIdx] = {
            ...freshNodes[freshIdx],
            isExpanded: false,
            isLoading: false,
          };
          set((s) => ({
            databases: { ...s.databases, [connectionId]: freshNodes },
          }));
        }
        throw new Error("Failed to load containers");
      }
    } else {
      const updated = [...dbNodes];
      updated[nodeIndex] = { ...node, isExpanded: true };
      set((s) => ({
        databases: { ...s.databases, [connectionId]: updated },
      }));
    }
  },

  selectContainer: (connectionId, database, container, partitionKeyPaths) => {
    set({ selectedContainer: { connectionId, database, container, partitionKeyPaths } });
  },

  clearSelection: () => set({ selectedContainer: null }),

  refresh: async (connectionId) => {
    await get().loadDatabases(connectionId);
  },
}));
