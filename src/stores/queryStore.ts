import { create } from "zustand";
import * as commands from "@/lib/commands";
import { formatError } from "@/lib/errors";
import { buildQueryHash } from "@/lib/queryInsights";
import type {
  ClientEncryptionPolicy,
  QueryHistoryEntry,
  QueryResult,
  QueryTab,
  SavedQuery,
  SavedQueryScope,
} from "@/lib/types";

/** Extract partition key value from a document given the path (mirrors Rust extract_partition_key_value). */
export function extractPartitionKeyValue(doc: Record<string, unknown>, pkPath: string): string {
  const parts = pkPath.split("/").filter((s) => s.length > 0);
  let current: unknown = doc;
  for (const part of parts) {
    if (current && typeof current === "object" && !Array.isArray(current)) {
      current = (current as Record<string, unknown>)[part];
    } else {
      return "";
    }
  }
  if (typeof current === "string") return current;
  if (typeof current === "number" || typeof current === "boolean") return String(current);
  if (current === null || current === undefined) return "";
  return JSON.stringify(current);
}

interface QueryState {
  tabs: QueryTab[];
  activeTabId: string | null;
  savedQueries: SavedQuery[];
  queryHistory: QueryHistoryEntry[];
  favoriteQueryKeys: string[];

  openTab: (params: {
    connectionId: string;
    database: string;
    container: string;
    partitionKeyPaths: string[];
    clientEncryptionPolicy?: ClientEncryptionPolicy | null;
    initialQuery?: string;
  }) => void;
  closeTab: (id: string) => void;
  setActiveTab: (id: string) => void;
  updateTab: (id: string, updates: Partial<QueryTab>) => void;
  executeQuery: (tabId: string) => Promise<void>;
  loadSavedQueries: (connectionId: string) => Promise<void>;
  saveQuery: (tabId: string, scope: SavedQueryScope, name: string) => Promise<SavedQuery | null>;
  updateSavedQuery: (request: {
    id: string;
    name: string;
    query: string;
    connection_id: string;
    database?: string;
    container?: string;
  }) => Promise<SavedQuery>;
  deleteSavedQuery: (id: string) => Promise<void>;
  toggleFavoriteQuery: (key: string) => void;
  clearQueryHistory: () => void;
  saveDocument: (tabId: string) => Promise<void>;
  deleteDocument: (tabId: string, documentId: string, partitionKeyValue: string) => Promise<void>;
}

let tabCounter = 0;
const QUERY_HISTORY_KEY = "cosmonaut.query-history.v1";
const FAVORITE_QUERY_KEYS = "cosmonaut.favorite-query-keys.v1";
const MAX_HISTORY_ITEMS = 200;
/** Default page size (`maxItems`) applied to a newly opened query tab. */
const DEFAULT_QUERY_PAGE_SIZE = 100;

function canUseStorage(): boolean {
  return typeof window !== "undefined" && !!window.localStorage;
}

function loadHistory(): QueryHistoryEntry[] {
  if (!canUseStorage()) return [];
  try {
    const raw = window.localStorage.getItem(QUERY_HISTORY_KEY);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function saveHistory(history: QueryHistoryEntry[]): void {
  if (!canUseStorage()) return;
  window.localStorage.setItem(QUERY_HISTORY_KEY, JSON.stringify(history));
}

function loadFavoriteKeys(): string[] {
  if (!canUseStorage()) return [];
  try {
    const raw = window.localStorage.getItem(FAVORITE_QUERY_KEYS);
    if (!raw) return [];
    const parsed = JSON.parse(raw);
    return Array.isArray(parsed) ? parsed : [];
  } catch {
    return [];
  }
}

function saveFavoriteKeys(keys: string[]): void {
  if (!canUseStorage()) return;
  window.localStorage.setItem(FAVORITE_QUERY_KEYS, JSON.stringify(keys));
}

export const useQueryStore = create<QueryState>((set, get) => ({
  tabs: [],
  activeTabId: null,
  savedQueries: [],
  queryHistory: loadHistory(),
  favoriteQueryKeys: loadFavoriteKeys(),

  openTab: ({
    connectionId,
    database,
    container,
    partitionKeyPaths,
    clientEncryptionPolicy,
    initialQuery,
  }) => {
    tabCounter++;
    const id = `tab-${tabCounter}`;
    const newTab: QueryTab = {
      id,
      title: `${container}`,
      connectionId,
      database,
      container,
      partitionKeyPaths,
      clientEncryptionPolicy: clientEncryptionPolicy ?? null,
      selectedPartitionKeyPath: partitionKeyPaths[0] ?? null,
      useCrossPartition: false,
      query: initialQuery ?? "SELECT * FROM c",
      partitionKeyValue: "",
      maxItems: DEFAULT_QUERY_PAGE_SIZE,
      result: null,
      isExecuting: false,
      error: null,
      selectedDocumentIndex: null,
      editedDocument: null,
      resultView: "table",
    };
    set((state) => ({
      tabs: [...state.tabs, newTab],
      activeTabId: id,
    }));

    if (clientEncryptionPolicy === undefined) {
      void commands
        .getContainerSettings({
          connection_id: connectionId,
          database,
          container,
        })
        .then((settings) => {
          set((state) => ({
            tabs: state.tabs.map((tab) =>
              tab.id === id
                ? { ...tab, clientEncryptionPolicy: settings.client_encryption_policy ?? null }
                : tab,
            ),
          }));
        })
        .catch(() => {
          // Best-effort metadata hydration; query execution should still work without it.
        });
    }
  },

  closeTab: (id) => {
    set((state) => {
      const tabs = state.tabs.filter((t) => t.id !== id);
      let activeTabId = state.activeTabId;
      if (activeTabId === id) {
        activeTabId = tabs.length > 0 ? tabs[tabs.length - 1].id : null;
      }
      return { tabs, activeTabId };
    });
  },

  setActiveTab: (id) => set({ activeTabId: id }),

  updateTab: (id, updates) => {
    set((state) => ({
      tabs: state.tabs.map((t) => (t.id === id ? { ...t, ...updates } : t)),
    }));
  },

  executeQuery: async (tabId) => {
    const state = get();
    const tab = state.tabs.find((t) => t.id === tabId);
    if (!tab) return;
    const queryText = tab.query.trim();
    if (!queryText) {
      set((s) => ({
        tabs: s.tabs.map((t) =>
          t.id === tabId
            ? {
                ...t,
                isExecuting: false,
                result: null,
                selectedDocumentIndex: null,
                error: "Query is empty. Enter a SQL query before executing.",
              }
            : t,
        ),
      }));
      return;
    }

    set((s) => ({
      tabs: s.tabs.map((t) =>
        t.id === tabId
          ? { ...t, isExecuting: true, error: null, result: null, selectedDocumentIndex: null }
          : t,
      ),
    }));

    try {
      const result: QueryResult = await commands.executeQuery({
        connection_id: tab.connectionId,
        database: tab.database,
        container: tab.container,
        query: queryText,
        partition_key_value: tab.useCrossPartition
          ? null
          : tab.partitionKeyValue.trim()
            ? tab.partitionKeyValue
            : null,
        max_items: tab.maxItems,
      });
      set((s) => ({
        tabs: s.tabs.map((t) => (t.id === tabId ? { ...t, isExecuting: false, result } : t)),
      }));
      const entry: QueryHistoryEntry = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
        connectionId: tab.connectionId,
        database: tab.database,
        container: tab.container,
        query: queryText,
        queryHash: buildQueryHash(queryText),
        executedAt: new Date().toISOString(),
        requestCharge: result.request_charge,
        durationMs: Number(result.duration_ms),
        resultCount: result.count,
        roundTrips: result.query_stats?.round_trips,
        retrievedDocumentCount: result.query_stats?.retrieved_document_count,
        outputDocumentCount: result.query_stats?.output_document_count,
        useCrossPartition: tab.useCrossPartition,
        partitionKeyValue: tab.useCrossPartition ? null : tab.partitionKeyValue.trim() || null,
        success: true,
      };
      const history = [entry, ...get().queryHistory].slice(0, MAX_HISTORY_ITEMS);
      set({ queryHistory: history });
      saveHistory(history);
    } catch (err: unknown) {
      const message = formatError(err);
      set((s) => ({
        tabs: s.tabs.map((t) =>
          t.id === tabId ? { ...t, isExecuting: false, error: message } : t,
        ),
      }));
      const entry: QueryHistoryEntry = {
        id: `${Date.now()}-${Math.random().toString(36).slice(2, 8)}`,
        connectionId: tab.connectionId,
        database: tab.database,
        container: tab.container,
        query: queryText,
        queryHash: buildQueryHash(queryText),
        executedAt: new Date().toISOString(),
        useCrossPartition: tab.useCrossPartition,
        partitionKeyValue: tab.useCrossPartition ? null : tab.partitionKeyValue.trim() || null,
        success: false,
        error: message,
      };
      const history = [entry, ...get().queryHistory].slice(0, MAX_HISTORY_ITEMS);
      set({ queryHistory: history });
      saveHistory(history);
    }
  },

  loadSavedQueries: async (connectionId) => {
    const savedQueries = await commands.listSavedQueries(connectionId);
    set({ savedQueries });
  },

  saveQuery: async (tabId, scope, name) => {
    const state = get();
    const tab = state.tabs.find((t) => t.id === tabId);
    if (!tab) return null;

    const request = {
      name,
      query: tab.query,
      connection_id: tab.connectionId,
      database: scope === "collection" ? tab.database : undefined,
      container: scope === "collection" ? tab.container : undefined,
    };

    const saved = await commands.saveSavedQuery(request);
    set((s) => {
      const existingIndex = s.savedQueries.findIndex((q) => q.id === saved.id);
      if (existingIndex === -1) {
        return { savedQueries: [...s.savedQueries, saved] };
      }
      const updated = [...s.savedQueries];
      updated[existingIndex] = saved;
      return { savedQueries: updated };
    });
    return saved;
  },

  updateSavedQuery: async (request) => {
    const saved = await commands.saveSavedQuery(request);
    set((s) => {
      const existingIndex = s.savedQueries.findIndex((q) => q.id === saved.id);
      if (existingIndex === -1) {
        return { savedQueries: [...s.savedQueries, saved] };
      }
      const updated = [...s.savedQueries];
      updated[existingIndex] = saved;
      return { savedQueries: updated };
    });
    return saved;
  },

  deleteSavedQuery: async (id) => {
    await commands.deleteSavedQuery(id);
    set((s) => ({ savedQueries: s.savedQueries.filter((q) => q.id !== id) }));
  },

  toggleFavoriteQuery: (key) => {
    const current = get().favoriteQueryKeys;
    const has = current.includes(key);
    const next = has ? current.filter((k) => k !== key) : [...current, key];
    set({ favoriteQueryKeys: next });
    saveFavoriteKeys(next);
  },

  clearQueryHistory: () => {
    set({ queryHistory: [] });
    saveHistory([]);
  },

  saveDocument: async (tabId) => {
    const state = get();
    const tab = state.tabs.find((t) => t.id === tabId);
    if (!tab || tab.editedDocument === null) return;

    try {
      const doc = JSON.parse(tab.editedDocument);

      // Extract partition key from the document itself (works for cross-partition queries)
      const pkPath = tab.partitionKeyPaths[0] ?? "";
      const partitionKeyValue = extractPartitionKeyValue(doc, pkPath) || tab.partitionKeyValue;

      // Use update (replace) for existing documents, save (upsert) for new
      const isExisting = tab.selectedDocumentIndex !== null;
      const saved = isExisting
        ? await commands.updateDocument(
            tab.connectionId,
            tab.database,
            tab.container,
            doc,
            partitionKeyValue,
          )
        : await commands.saveDocument(
            tab.connectionId,
            tab.database,
            tab.container,
            doc,
            partitionKeyValue,
          );

      // Update the document in results
      set((s) => ({
        tabs: s.tabs.map((t) => {
          if (t.id !== tabId || !t.result || t.selectedDocumentIndex === null) return t;
          const documents = [...t.result.documents];
          documents[t.selectedDocumentIndex] = saved;
          return {
            ...t,
            result: { ...t.result, documents },
            editedDocument: JSON.stringify(saved, null, 2),
          };
        }),
      }));
    } catch (err: unknown) {
      const message = formatError(err);
      throw new Error(message);
    }
  },

  deleteDocument: async (tabId, documentId, partitionKeyValue) => {
    const state = get();
    const tab = state.tabs.find((t) => t.id === tabId);
    if (!tab) return;

    await commands.deleteDocument({
      connection_id: tab.connectionId,
      database: tab.database,
      container: tab.container,
      document_id: documentId,
      partition_key_value: partitionKeyValue,
    });

    // Remove from results
    set((s) => ({
      tabs: s.tabs.map((t) => {
        if (t.id !== tabId || !t.result) return t;
        const documents = t.result.documents.filter(
          (d) => (d as Record<string, unknown>).id !== documentId,
        );
        return {
          ...t,
          result: { ...t.result, documents, count: documents.length },
          selectedDocumentIndex: null,
          editedDocument: null,
          resultView: "table",
        };
      }),
    }));
  },
}));
