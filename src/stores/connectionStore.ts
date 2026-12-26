import { create } from "zustand";
import * as commands from "@/lib/commands";
import type { AuthMode, ConnectionDecryptionProfile, ConnectionInfo } from "@/lib/types";

interface ConnectionState {
  connections: ConnectionInfo[];
  activeConnectionId: string | null;
  isLoading: boolean;
  /** True once connections have been loaded at least once, so first-run UI does not flash. */
  hasLoaded: boolean;
  showManager: boolean;
  editingConnection: ConnectionInfo | null;

  setShowManager: (show: boolean) => void;
  setEditingConnection: (conn: ConnectionInfo | null) => void;
  loadConnections: () => Promise<void>;
  saveConnection: (
    name: string,
    endpoint: string,
    key: string,
    authMode?: AuthMode,
    decryptionProfile?: ConnectionDecryptionProfile | null,
    id?: string,
  ) => Promise<ConnectionInfo>;
  saveConnectionViaAzureCli: (params: {
    name: string;
    endpoint: string;
    resourceGroup: string;
    accountName: string;
    subscriptionId?: string;
    useSecondaryKey?: boolean;
    authMode?: AuthMode;
    decryptionProfile?: ConnectionDecryptionProfile | null;
    id?: string;
  }) => Promise<ConnectionInfo>;
  deleteConnection: (id: string) => Promise<void>;
  testConnection: (id: string) => Promise<boolean>;
  setActiveConnection: (id: string | null) => void;
  /** Add the read-only sample connection and return its id, for onboarding. */
  addSampleConnection: () => Promise<string>;
}

export const useConnectionStore = create<ConnectionState>((set, get) => ({
  connections: [],
  activeConnectionId: null,
  isLoading: false,
  hasLoaded: false,
  showManager: false,
  editingConnection: null,

  setShowManager: (show) => set({ showManager: show }),
  setEditingConnection: (conn) => set({ editingConnection: conn }),

  loadConnections: async () => {
    set({ isLoading: true });
    try {
      const connections = await commands.listConnections();
      set({ connections });
    } finally {
      set({ isLoading: false, hasLoaded: true });
    }
  },

  saveConnection: async (name, endpoint, key, authMode, decryptionProfile, id) => {
    const result = await commands.saveConnection(
      name,
      endpoint,
      key,
      authMode,
      decryptionProfile,
      id,
    );
    await get().loadConnections();
    return result;
  },

  saveConnectionViaAzureCli: async (params) => {
    const result = await commands.saveConnectionViaAzureCli(params);
    await get().loadConnections();
    return result;
  },

  deleteConnection: async (id) => {
    await commands.deleteConnection(id);
    const state = get();
    if (state.activeConnectionId === id) {
      set({ activeConnectionId: null });
    }
    await state.loadConnections();
  },

  testConnection: async (id) => {
    return commands.testConnection(id);
  },

  setActiveConnection: (id) => set({ activeConnectionId: id }),

  addSampleConnection: async () => {
    const sample = await commands.addSampleConnection();
    await get().loadConnections();
    set({ activeConnectionId: sample.id });
    return sample.id;
  },
}));
