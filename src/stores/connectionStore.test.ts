import { beforeEach, describe, expect, it } from "vitest";
import type { ConnectionInfo } from "@/lib/types";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { useConnectionStore } from "./connectionStore";

function connection(id: string, name = `Conn ${id}`): ConnectionInfo {
  return {
    id,
    name,
    endpoint: `https://${id}.documents.azure.com:443/`,
    auth_mode: "key",
    decryption_profile: null,
    azure_resource: null,
  };
}

/** Zustand stores are module singletons; reset state between tests. */
function resetStore(): void {
  useConnectionStore.setState({
    connections: [],
    activeConnectionId: null,
    isLoading: false,
    hasLoaded: false,
    showManager: false,
    editingConnection: null,
  });
}

describe("connectionStore", () => {
  beforeEach(() => {
    resetInvoke();
    resetStore();
  });

  it("loads connections from the backend", async () => {
    routeInvoke({ list_connections: [connection("a"), connection("b")] });

    await useConnectionStore.getState().loadConnections();

    expect(useConnectionStore.getState().connections).toHaveLength(2);
    expect(useConnectionStore.getState().connections[0].id).toBe("a");
  });

  it("clears isLoading even when loading fails", async () => {
    routeInvoke({
      list_connections: () => {
        throw new Error("backend down");
      },
    });

    await expect(useConnectionStore.getState().loadConnections()).rejects.toThrow("backend down");

    // A stuck spinner is worse than a visible error, so isLoading must reset.
    expect(useConnectionStore.getState().isLoading).toBe(false);
  });

  it("reloads the list after saving so the UI reflects the new connection", async () => {
    const saved = connection("new", "Saved");
    let listed: ConnectionInfo[] = [];
    routeInvoke({
      save_connection: () => {
        listed = [saved];
        return saved;
      },
      list_connections: () => listed,
    });

    const result = await useConnectionStore
      .getState()
      .saveConnection("Saved", "https://new.documents.azure.com:443/", "key");

    expect(result.id).toBe("new");
    expect(useConnectionStore.getState().connections).toEqual([saved]);
  });

  it("passes the decryption profile and id through to the backend", async () => {
    routeInvoke({ save_connection: connection("x"), list_connections: [] });
    const profile = { auth_method: "azureCli", key_vault_key_id: "https://v/keys/k" } as const;

    await useConnectionStore
      .getState()
      .saveConnection("Name", "https://e/", "key", "key", profile, "existing-id");

    expect(invocationsOf("save_connection")[0]).toMatchObject({
      name: "Name",
      authMode: "key",
      decryptionProfile: profile,
      id: "existing-id",
    });
  });

  it("passes the Entra ID auth mode through to the backend", async () => {
    routeInvoke({ save_connection: connection("x"), list_connections: [] });

    await useConnectionStore
      .getState()
      .saveConnection("Name", "https://e/", "", "entra_id", null, undefined);

    expect(invocationsOf("save_connection")[0]).toMatchObject({
      name: "Name",
      authMode: "entra_id",
      key: "",
    });
  });

  it("reloads the list after saving via Azure CLI", async () => {
    const saved = connection("cli");
    routeInvoke({ save_connection_via_azure_cli: saved, list_connections: [saved] });

    await useConnectionStore.getState().saveConnectionViaAzureCli({
      name: "CLI",
      endpoint: "https://cli.documents.azure.com:443/",
      resourceGroup: "rg",
      accountName: "acct",
    });

    expect(useConnectionStore.getState().connections).toEqual([saved]);
  });

  it("clears the active connection when that connection is deleted", async () => {
    routeInvoke({ delete_connection: null, list_connections: [] });
    useConnectionStore.setState({ activeConnectionId: "doomed" });

    await useConnectionStore.getState().deleteConnection("doomed");

    expect(useConnectionStore.getState().activeConnectionId).toBeNull();
  });

  it("keeps the active connection when a different one is deleted", async () => {
    const keeper = connection("keeper");
    routeInvoke({ delete_connection: null, list_connections: [keeper] });
    useConnectionStore.setState({ activeConnectionId: "keeper" });

    await useConnectionStore.getState().deleteConnection("other");

    expect(useConnectionStore.getState().activeConnectionId).toBe("keeper");
  });

  it("returns the backend verdict from testConnection", async () => {
    routeInvoke({ test_connection: true });
    await expect(useConnectionStore.getState().testConnection("a")).resolves.toBe(true);

    routeInvoke({ test_connection: false });
    await expect(useConnectionStore.getState().testConnection("a")).resolves.toBe(false);
  });

  it("exposes manager and editing UI state", () => {
    const store = useConnectionStore.getState();

    store.setShowManager(true);
    expect(useConnectionStore.getState().showManager).toBe(true);

    const editing = connection("edit");
    store.setEditingConnection(editing);
    expect(useConnectionStore.getState().editingConnection).toEqual(editing);

    store.setEditingConnection(null);
    expect(useConnectionStore.getState().editingConnection).toBeNull();
  });

  it("tracks the active connection id", () => {
    useConnectionStore.getState().setActiveConnection("a");
    expect(useConnectionStore.getState().activeConnectionId).toBe("a");

    useConnectionStore.getState().setActiveConnection(null);
    expect(useConnectionStore.getState().activeConnectionId).toBeNull();
  });

  it("adds the sample connection and makes it active for onboarding", async () => {
    const sample = connection("cosmonaut-sample-connection", "Sample data (read-only)");
    routeInvoke({
      add_sample_connection: sample,
      list_connections: [sample],
    });

    const id = await useConnectionStore.getState().addSampleConnection();

    expect(id).toBe("cosmonaut-sample-connection");
    expect(invocationsOf("add_sample_connection")).toHaveLength(1);
    // Reloaded and selected, so the explorer opens straight onto it.
    expect(useConnectionStore.getState().connections).toHaveLength(1);
    expect(useConnectionStore.getState().activeConnectionId).toBe("cosmonaut-sample-connection");
  });
});
