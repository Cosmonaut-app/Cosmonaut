import { beforeEach, describe, expect, it } from "vitest";
import type { ContainerInfo, DatabaseInfo } from "@/lib/types";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { useExplorerStore } from "./explorerStore";

const db = (id: string): DatabaseInfo => ({ id });

const container = (id: string, paths: string[] = ["/pk"]): ContainerInfo => ({
  id,
  partition_key_paths: paths,
  client_encryption_policy: null,
});

function resetStore(): void {
  useExplorerStore.setState({ databases: {}, isLoading: false, selectedContainer: null });
}

/** A promise whose resolution the test controls, for interleaving assertions. */
function deferred<T>() {
  let resolve!: (value: T) => void;
  const promise = new Promise<T>((r) => {
    resolve = r;
  });
  return { promise, resolve };
}

describe("explorerStore", () => {
  beforeEach(() => {
    resetInvoke();
    resetStore();
  });

  describe("loadDatabases", () => {
    it("stores databases collapsed and unloaded, keyed by connection", async () => {
      routeInvoke({ list_databases: [db("orders"), db("billing")] });

      await useExplorerStore.getState().loadDatabases("conn-1");

      const nodes = useExplorerStore.getState().databases["conn-1"];
      expect(nodes).toHaveLength(2);
      expect(nodes[0]).toMatchObject({ isExpanded: false, isLoading: false, containers: [] });
      expect(nodes[0].info.id).toBe("orders");
    });

    it("keeps connections isolated from each other", async () => {
      routeInvoke({ list_databases: (args: { connectionId: string }) => [db(args.connectionId)] });

      await useExplorerStore.getState().loadDatabases("conn-1");
      await useExplorerStore.getState().loadDatabases("conn-2");

      const { databases } = useExplorerStore.getState();
      expect(databases["conn-1"][0].info.id).toBe("conn-1");
      expect(databases["conn-2"][0].info.id).toBe("conn-2");
    });

    it("clears isLoading even when the backend fails", async () => {
      routeInvoke({
        list_databases: () => {
          throw new Error("unreachable");
        },
      });

      await expect(useExplorerStore.getState().loadDatabases("conn-1")).rejects.toThrow(
        "unreachable",
      );
      expect(useExplorerStore.getState().isLoading).toBe(false);
    });
  });

  describe("toggleDatabase", () => {
    beforeEach(async () => {
      routeInvoke({ list_databases: [db("orders")] });
      await useExplorerStore.getState().loadDatabases("conn-1");
      resetInvoke();
    });

    it("lazily loads containers on first expand", async () => {
      routeInvoke({ list_containers: [container("items")] });

      await useExplorerStore.getState().toggleDatabase("conn-1", "orders");

      const node = useExplorerStore.getState().databases["conn-1"][0];
      expect(node.isExpanded).toBe(true);
      expect(node.isLoading).toBe(false);
      expect(node.containers.map((c) => c.id)).toEqual(["items"]);
    });

    it("sorts containers by name, numbers by value", async () => {
      // The REST feed returns containers in service order, which is arbitrary.
      routeInvoke({
        list_containers: [
          container("shard-10"),
          container("Orders"),
          container("shard-2"),
          container("audit"),
        ],
      });

      await useExplorerStore.getState().toggleDatabase("conn-1", "orders");

      expect(
        useExplorerStore.getState().databases["conn-1"][0].containers.map((c) => c.id),
      ).toEqual(["audit", "Orders", "shard-2", "shard-10"]);
    });

    it("does not refetch containers on a later expand", async () => {
      routeInvoke({ list_containers: [container("items")] });

      await useExplorerStore.getState().toggleDatabase("conn-1", "orders"); // expand + fetch
      await useExplorerStore.getState().toggleDatabase("conn-1", "orders"); // collapse
      await useExplorerStore.getState().toggleDatabase("conn-1", "orders"); // expand, cached

      expect(invocationsOf("list_containers")).toHaveLength(1);
      expect(useExplorerStore.getState().databases["conn-1"][0].isExpanded).toBe(true);
    });

    it("collapses without touching the backend", async () => {
      routeInvoke({ list_containers: [container("items")] });
      await useExplorerStore.getState().toggleDatabase("conn-1", "orders");

      await useExplorerStore.getState().toggleDatabase("conn-1", "orders");

      expect(useExplorerStore.getState().databases["conn-1"][0].isExpanded).toBe(false);
      expect(invocationsOf("list_containers")).toHaveLength(1);
    });

    it("marks the node loading while containers are in flight", async () => {
      const gate = deferred<ContainerInfo[]>();
      routeInvoke({ list_containers: () => gate.promise });

      const pending = useExplorerStore.getState().toggleDatabase("conn-1", "orders");

      const loadingNode = useExplorerStore.getState().databases["conn-1"][0];
      expect(loadingNode.isLoading).toBe(true);
      expect(loadingNode.isExpanded).toBe(true);

      gate.resolve([container("items")]);
      await pending;

      expect(useExplorerStore.getState().databases["conn-1"][0].isLoading).toBe(false);
    });

    it("collapses the node again when container loading fails", async () => {
      routeInvoke({
        list_containers: () => {
          throw new Error("boom");
        },
      });

      await expect(useExplorerStore.getState().toggleDatabase("conn-1", "orders")).rejects.toThrow(
        "Failed to load containers",
      );

      const node = useExplorerStore.getState().databases["conn-1"][0];
      expect(node.isExpanded).toBe(false);
      expect(node.isLoading).toBe(false);
      expect(node.containers).toEqual([]);
    });

    it("does not clobber a concurrent reload that replaced the node list", async () => {
      // Regression guard: the expand path re-reads state after awaiting, so a
      // refresh landing mid-flight must survive rather than be overwritten by
      // the stale pre-await snapshot.
      const gate = deferred<ContainerInfo[]>();
      routeInvoke({
        list_containers: () => gate.promise,
        list_databases: [db("orders"), db("archive")],
      });

      const expanding = useExplorerStore.getState().toggleDatabase("conn-1", "orders");
      await useExplorerStore.getState().loadDatabases("conn-1");

      gate.resolve([container("items")]);
      await expanding;

      const nodes = useExplorerStore.getState().databases["conn-1"];
      expect(nodes.map((n) => n.info.id)).toEqual(["orders", "archive"]);
      expect(nodes[0].containers.map((c) => c.id)).toEqual(["items"]);
    });

    it("ignores unknown connections and databases", async () => {
      routeInvoke({});

      await expect(
        useExplorerStore.getState().toggleDatabase("no-such-conn", "orders"),
      ).resolves.toBeUndefined();
      await expect(
        useExplorerStore.getState().toggleDatabase("conn-1", "no-such-db"),
      ).resolves.toBeUndefined();
    });
  });

  describe("selection", () => {
    it("records and clears the selected container", () => {
      useExplorerStore.getState().selectContainer("conn-1", "orders", "items", ["/tenantId"]);

      expect(useExplorerStore.getState().selectedContainer).toEqual({
        connectionId: "conn-1",
        database: "orders",
        container: "items",
        partitionKeyPaths: ["/tenantId"],
      });

      useExplorerStore.getState().clearSelection();
      expect(useExplorerStore.getState().selectedContainer).toBeNull();
    });
  });

  describe("refresh", () => {
    it("re-reads databases and drops previously loaded containers", async () => {
      routeInvoke({ list_databases: [db("orders")], list_containers: [container("items")] });
      await useExplorerStore.getState().loadDatabases("conn-1");
      await useExplorerStore.getState().toggleDatabase("conn-1", "orders");
      expect(useExplorerStore.getState().databases["conn-1"][0].containers).toHaveLength(1);

      await useExplorerStore.getState().refresh("conn-1");

      // Refresh intentionally resets to the collapsed, unloaded state.
      expect(useExplorerStore.getState().databases["conn-1"][0]).toMatchObject({
        isExpanded: false,
        containers: [],
      });
    });
  });
});
