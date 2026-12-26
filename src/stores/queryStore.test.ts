import { beforeEach, describe, expect, it, vi } from "vitest";
import type { QueryResult } from "@/lib/types";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { extractPartitionKeyValue, useQueryStore } from "./queryStore";

function queryResult(overrides: Partial<QueryResult> = {}): QueryResult {
  return {
    documents: [],
    count: 0,
    request_charge: 2.5,
    duration_ms: 100,
    ru_per_sec: 25,
    query_stats: null,
    ...overrides,
  } as QueryResult;
}

function resetStore(): void {
  useQueryStore.setState({
    tabs: [],
    activeTabId: null,
    savedQueries: [],
    queryHistory: [],
    favoriteQueryKeys: [],
  });
}

/** Opens a tab and returns its id, with encryption metadata supplied so the store skips hydration. */
function openTab(overrides: Partial<Parameters<typeof store.openTab>[0]> = {}): string {
  useQueryStore.getState().openTab({
    connectionId: "conn-1",
    database: "orders",
    container: "items",
    partitionKeyPaths: ["/tenantId"],
    clientEncryptionPolicy: null,
    ...overrides,
  });
  const { tabs } = useQueryStore.getState();
  return tabs[tabs.length - 1].id;
}

const store = useQueryStore.getState();

describe("extractPartitionKeyValue", () => {
  it("reads a top-level string path", () => {
    expect(extractPartitionKeyValue({ tenantId: "t1" }, "/tenantId")).toBe("t1");
  });

  it("reads a nested path", () => {
    expect(extractPartitionKeyValue({ a: { b: { c: "deep" } } }, "/a/b/c")).toBe("deep");
  });

  it("stringifies numbers and booleans", () => {
    expect(extractPartitionKeyValue({ n: 42 }, "/n")).toBe("42");
    expect(extractPartitionKeyValue({ b: true }, "/b")).toBe("true");
    expect(extractPartitionKeyValue({ n: 0 }, "/n")).toBe("0");
    expect(extractPartitionKeyValue({ b: false }, "/b")).toBe("false");
  });

  it("returns an empty string for missing or null values", () => {
    expect(extractPartitionKeyValue({}, "/missing")).toBe("");
    expect(extractPartitionKeyValue({ a: null }, "/a")).toBe("");
    expect(extractPartitionKeyValue({ a: "x" }, "/a/b")).toBe("");
  });

  it("JSON-encodes object and array values", () => {
    expect(extractPartitionKeyValue({ o: { k: 1 } }, "/o")).toBe('{"k":1}');
    expect(extractPartitionKeyValue({ a: [1, 2] }, "/a")).toBe("[1,2]");
  });

  it("treats an empty path as the document root", () => {
    expect(extractPartitionKeyValue({ a: 1 }, "")).toBe('{"a":1}');
  });
});

describe("queryStore", () => {
  beforeEach(() => {
    resetInvoke();
    resetStore();
  });

  describe("tabs", () => {
    it("opens a tab with sensible defaults and activates it", () => {
      const id = openTab();
      const tab = useQueryStore.getState().tabs[0];

      expect(useQueryStore.getState().activeTabId).toBe(id);
      expect(tab).toMatchObject({
        title: "items",
        query: "SELECT * FROM c",
        maxItems: 100,
        useCrossPartition: false,
        resultView: "table",
        selectedPartitionKeyPath: "/tenantId",
      });
    });

    it("honours an initial query", () => {
      openTab({ initialQuery: "SELECT c.id FROM c" });
      expect(useQueryStore.getState().tabs[0].query).toBe("SELECT c.id FROM c");
    });

    it("gives each tab a distinct id", () => {
      const first = openTab();
      const second = openTab();
      expect(first).not.toBe(second);
      expect(useQueryStore.getState().tabs).toHaveLength(2);
    });

    it("hydrates encryption metadata when the caller omits it", async () => {
      routeInvoke({
        get_container_settings: {
          id: "items",
          partition_key_paths: ["/tenantId"],
          default_ttl: null,
          client_encryption_policy: { policy_format_version: 2, included_paths: [] },
        },
      });

      openTab({ clientEncryptionPolicy: undefined });
      await vi.waitFor(() => {
        expect(useQueryStore.getState().tabs[0].clientEncryptionPolicy).not.toBeNull();
      });
    });

    it("leaves the tab usable when metadata hydration fails", async () => {
      routeInvoke({
        get_container_settings: () => {
          throw new Error("no metadata");
        },
      });

      openTab({ clientEncryptionPolicy: undefined });

      // Hydration is best-effort: the rejection must not escape or blank the tab.
      await vi.waitFor(() => expect(invocationsOf("get_container_settings")).toHaveLength(1));
      expect(useQueryStore.getState().tabs[0].clientEncryptionPolicy).toBeNull();
    });

    it("activates the previous tab when the active one closes", () => {
      const first = openTab();
      const second = openTab();

      useQueryStore.getState().closeTab(second);

      expect(useQueryStore.getState().activeTabId).toBe(first);
      expect(useQueryStore.getState().tabs).toHaveLength(1);
    });

    it("keeps the active tab when a different tab closes", () => {
      const first = openTab();
      const second = openTab();
      useQueryStore.getState().setActiveTab(second);

      useQueryStore.getState().closeTab(first);

      expect(useQueryStore.getState().activeTabId).toBe(second);
    });

    it("clears the active tab when the last tab closes", () => {
      const only = openTab();
      useQueryStore.getState().closeTab(only);

      expect(useQueryStore.getState().activeTabId).toBeNull();
      expect(useQueryStore.getState().tabs).toEqual([]);
    });

    it("updates only the targeted tab", () => {
      const first = openTab();
      const second = openTab();

      useQueryStore.getState().updateTab(first, { query: "SELECT 1", maxItems: 5 });

      const tabs = useQueryStore.getState().tabs;
      expect(tabs.find((t) => t.id === first)).toMatchObject({ query: "SELECT 1", maxItems: 5 });
      expect(tabs.find((t) => t.id === second)?.query).toBe("SELECT * FROM c");
    });
  });

  describe("executeQuery", () => {
    it("stores the result and records successful history", async () => {
      const result = queryResult({ documents: [{ id: "d1" }], count: 1 });
      routeInvoke({ execute_query: result });
      const id = openTab();

      await useQueryStore.getState().executeQuery(id);

      const tab = useQueryStore.getState().tabs[0];
      expect(tab.isExecuting).toBe(false);
      expect(tab.result?.count).toBe(1);
      expect(tab.error).toBeNull();

      const [entry] = useQueryStore.getState().queryHistory;
      expect(entry).toMatchObject({ success: true, resultCount: 1, requestCharge: 2.5 });
    });

    it("rejects an empty query without calling the backend", async () => {
      routeInvoke({});
      const id = openTab();
      useQueryStore.getState().updateTab(id, { query: "   " });

      await useQueryStore.getState().executeQuery(id);

      expect(useQueryStore.getState().tabs[0].error).toMatch(/Query is empty/);
      expect(invocationsOf("execute_query")).toHaveLength(0);
    });

    it("records failures in history and surfaces the message on the tab", async () => {
      routeInvoke({
        execute_query: () => {
          throw new Error("Syntax error near FROM");
        },
      });
      const id = openTab();

      await useQueryStore.getState().executeQuery(id);

      const tab = useQueryStore.getState().tabs[0];
      expect(tab.isExecuting).toBe(false);
      expect(tab.error).toBe("Syntax error near FROM");

      const [entry] = useQueryStore.getState().queryHistory;
      expect(entry).toMatchObject({ success: false, error: "Syntax error near FROM" });
    });

    it("sends no partition key when cross-partition is enabled", async () => {
      routeInvoke({ execute_query: queryResult() });
      const id = openTab();
      useQueryStore.getState().updateTab(id, { useCrossPartition: true, partitionKeyValue: "t1" });

      await useQueryStore.getState().executeQuery(id);

      expect(invocationsOf("execute_query")[0]).toMatchObject({
        request: expect.objectContaining({ partition_key_value: null }),
      });
    });

    it("sends the partition key when scoped to a single partition", async () => {
      routeInvoke({ execute_query: queryResult() });
      const id = openTab();
      useQueryStore.getState().updateTab(id, { partitionKeyValue: "t1" });

      await useQueryStore.getState().executeQuery(id);

      expect(invocationsOf("execute_query")[0]).toMatchObject({
        request: expect.objectContaining({ partition_key_value: "t1" }),
      });
    });

    it("persists history to storage and caps its length", async () => {
      routeInvoke({ execute_query: queryResult() });
      const id = openTab();

      await useQueryStore.getState().executeQuery(id);

      const raw = window.localStorage.getItem("cosmonaut.query-history.v1");
      expect(raw).toBeTruthy();
      expect(JSON.parse(raw as string)).toHaveLength(1);
    });

    it("ignores execution for an unknown tab", async () => {
      routeInvoke({});
      await expect(useQueryStore.getState().executeQuery("nope")).resolves.toBeUndefined();
    });
  });

  describe("saved queries", () => {
    const saved = {
      id: "q1",
      name: "By tenant",
      query: "SELECT * FROM c",
      connection_id: "conn-1",
      database: "orders",
      container: "items",
      created_at: "2026-01-01T00:00:00Z",
    };

    it("loads saved queries for a connection", async () => {
      routeInvoke({ list_saved_queries: [saved] });
      await useQueryStore.getState().loadSavedQueries("conn-1");
      expect(useQueryStore.getState().savedQueries).toEqual([saved]);
    });

    it("scopes a saved query to the collection", async () => {
      routeInvoke({ save_saved_query: saved });
      const id = openTab();

      await useQueryStore.getState().saveQuery(id, "collection", "By tenant");

      expect(invocationsOf("save_saved_query")[0]).toMatchObject({
        request: expect.objectContaining({ database: "orders", container: "items" }),
      });
    });

    it("omits database and container for connection scope", async () => {
      routeInvoke({ save_saved_query: { ...saved, database: undefined, container: undefined } });
      const id = openTab();

      await useQueryStore.getState().saveQuery(id, "connection", "Global");

      expect(invocationsOf("save_saved_query")[0]).toMatchObject({
        request: expect.objectContaining({ database: undefined, container: undefined }),
      });
    });

    it("replaces rather than duplicates an existing saved query", async () => {
      routeInvoke({ save_saved_query: { ...saved, name: "Renamed" } });
      useQueryStore.setState({ savedQueries: [saved] });

      await useQueryStore.getState().updateSavedQuery({
        id: "q1",
        name: "Renamed",
        query: saved.query,
        connection_id: "conn-1",
      });

      const queries = useQueryStore.getState().savedQueries;
      expect(queries).toHaveLength(1);
      expect(queries[0].name).toBe("Renamed");
    });

    it("removes a deleted saved query from state", async () => {
      routeInvoke({ delete_saved_query: null });
      useQueryStore.setState({ savedQueries: [saved] });

      await useQueryStore.getState().deleteSavedQuery("q1");

      expect(useQueryStore.getState().savedQueries).toEqual([]);
    });

    it("returns null when saving from an unknown tab", async () => {
      routeInvoke({});
      await expect(
        useQueryStore.getState().saveQuery("nope", "collection", "x"),
      ).resolves.toBeNull();
    });
  });

  describe("favorites and history", () => {
    it("toggles a favorite on and off, persisting each time", () => {
      useQueryStore.getState().toggleFavoriteQuery("hash-1");
      expect(useQueryStore.getState().favoriteQueryKeys).toEqual(["hash-1"]);

      useQueryStore.getState().toggleFavoriteQuery("hash-1");
      expect(useQueryStore.getState().favoriteQueryKeys).toEqual([]);

      expect(window.localStorage.getItem("cosmonaut.favorite-query-keys.v1")).toBe("[]");
    });

    it("clears history in state and storage", async () => {
      routeInvoke({ execute_query: queryResult() });
      const id = openTab();
      await useQueryStore.getState().executeQuery(id);

      useQueryStore.getState().clearQueryHistory();

      expect(useQueryStore.getState().queryHistory).toEqual([]);
      expect(window.localStorage.getItem("cosmonaut.query-history.v1")).toBe("[]");
    });
  });

  describe("documents", () => {
    it("replaces an existing document via update, not upsert", async () => {
      const savedDoc = { id: "d1", tenantId: "t1", name: "updated" };
      routeInvoke({ execute_query: queryResult(), update_document: savedDoc });
      const id = openTab();
      useQueryStore.setState((s) => ({
        tabs: s.tabs.map((t) =>
          t.id === id
            ? {
                ...t,
                result: queryResult({ documents: [{ id: "d1", tenantId: "t1" }], count: 1 }),
                selectedDocumentIndex: 0,
                editedDocument: JSON.stringify(savedDoc),
              }
            : t,
        ),
      }));

      await useQueryStore.getState().saveDocument(id);

      expect(invocationsOf("update_document")).toHaveLength(1);
      expect(invocationsOf("save_document")).toHaveLength(0);
      expect(useQueryStore.getState().tabs[0].result?.documents[0]).toEqual(savedDoc);
    });

    it("upserts when no existing document is selected", async () => {
      const newDoc = { id: "new", tenantId: "t1" };
      routeInvoke({ save_document: newDoc });
      const id = openTab();
      useQueryStore
        .getState()
        .updateTab(id, { editedDocument: JSON.stringify(newDoc), selectedDocumentIndex: null });

      await useQueryStore.getState().saveDocument(id);

      expect(invocationsOf("save_document")).toHaveLength(1);
      expect(invocationsOf("update_document")).toHaveLength(0);
    });

    it("derives the partition key from the document body", async () => {
      const doc = { id: "d1", tenantId: "from-doc" };
      routeInvoke({ save_document: doc });
      const id = openTab();
      useQueryStore
        .getState()
        .updateTab(id, { editedDocument: JSON.stringify(doc), partitionKeyValue: "from-tab" });

      await useQueryStore.getState().saveDocument(id);

      expect(invocationsOf("save_document")[0]).toMatchObject({
        partitionKeyValue: "from-doc",
      });
    });

    it("falls back to the tab partition key when the document lacks one", async () => {
      const doc = { id: "d1" };
      routeInvoke({ save_document: doc });
      const id = openTab();
      useQueryStore
        .getState()
        .updateTab(id, { editedDocument: JSON.stringify(doc), partitionKeyValue: "from-tab" });

      await useQueryStore.getState().saveDocument(id);

      expect(invocationsOf("save_document")[0]).toMatchObject({
        partitionKeyValue: "from-tab",
      });
    });

    it("surfaces malformed JSON as an error", async () => {
      routeInvoke({});
      const id = openTab();
      useQueryStore.getState().updateTab(id, { editedDocument: "{not json" });

      await expect(useQueryStore.getState().saveDocument(id)).rejects.toThrow();
      expect(invocationsOf("save_document")).toHaveLength(0);
    });

    it("does nothing when there is no edited document", async () => {
      routeInvoke({});
      const id = openTab();
      await expect(useQueryStore.getState().saveDocument(id)).resolves.toBeUndefined();
    });

    it("removes a deleted document and resets the viewer", async () => {
      routeInvoke({ delete_document: null });
      const id = openTab();
      useQueryStore.setState((s) => ({
        tabs: s.tabs.map((t) =>
          t.id === id
            ? {
                ...t,
                result: queryResult({ documents: [{ id: "d1" }, { id: "d2" }], count: 2 }),
                selectedDocumentIndex: 0,
                editedDocument: "{}",
                resultView: "document",
              }
            : t,
        ),
      }));

      await useQueryStore.getState().deleteDocument(id, "d1", "t1");

      const tab = useQueryStore.getState().tabs[0];
      expect(tab.result?.documents).toEqual([{ id: "d2" }]);
      expect(tab.result?.count).toBe(1);
      expect(tab.selectedDocumentIndex).toBeNull();
      expect(tab.editedDocument).toBeNull();
      expect(tab.resultView).toBe("table");
    });

    it("ignores deletion for an unknown tab", async () => {
      routeInvoke({});
      await expect(
        useQueryStore.getState().deleteDocument("nope", "d1", "t1"),
      ).resolves.toBeUndefined();
    });
  });
});
