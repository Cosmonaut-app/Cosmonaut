import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useConnectionStore } from "@/stores/connectionStore";
import { useExplorerStore } from "@/stores/explorerStore";
import { useQueryStore } from "@/stores/queryStore";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { Sidebar } from "./Sidebar";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccess(...args),
    error: (...args: unknown[]) => toastError(...args),
  },
}));

const connection = {
  id: "conn-1",
  name: "Primary",
  endpoint: "https://acct.documents.azure.com:443/",
  decryption_profile: null,
  azure_resource: null,
};

const savedQuery = (overrides: Record<string, unknown> = {}) => ({
  id: "q1",
  name: "By tenant",
  query: "SELECT * FROM c WHERE c.tenantId = 't1'",
  connection_id: "conn-1",
  database: "orders",
  container: "items",
  created_at: "2026-01-01T00:00:00Z",
  ...overrides,
});

function resetStores() {
  useConnectionStore.setState({
    connections: [],
    activeConnectionId: null,
    isLoading: false,
    showManager: false,
    editingConnection: null,
  } as never);
  useExplorerStore.setState({ databases: {}, isLoading: false, selectedContainer: null } as never);
  useQueryStore.setState({
    tabs: [],
    activeTabId: null,
    savedQueries: [],
    queryHistory: [],
    favoriteQueryKeys: [],
  } as never);
}

describe("Sidebar", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
    toastSuccess.mockClear();
    toastError.mockClear();
  });

  it("loads connections on mount", async () => {
    routeInvoke({ list_connections: [connection] });
    render(<Sidebar />);

    await waitFor(() => expect(invocationsOf("list_connections")).toHaveLength(1));
    expect(await screen.findByText("Primary")).toBeInTheDocument();
  });

  it("does not fetch saved queries until a connection is active", async () => {
    routeInvoke({ list_connections: [connection] });
    render(<Sidebar />);

    await waitFor(() => expect(invocationsOf("list_connections")).toHaveLength(1));
    expect(invocationsOf("list_saved_queries")).toHaveLength(0);
  });

  it("loads saved queries for the active connection", async () => {
    routeInvoke({ list_connections: [connection], list_saved_queries: [savedQuery()] });
    useConnectionStore.setState({ activeConnectionId: "conn-1" } as never);

    render(<Sidebar />);

    await waitFor(() => expect(invocationsOf("list_saved_queries")).toHaveLength(1));
    expect(await screen.findByText("By tenant")).toBeInTheDocument();
  });

  it("reports a saved-query load failure without stranding the panel", async () => {
    routeInvoke({
      list_connections: [connection],
      list_saved_queries: () => {
        throw new Error("store unavailable");
      },
    });
    useConnectionStore.setState({ activeConnectionId: "conn-1" } as never);

    render(<Sidebar />);

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("store unavailable")),
    );
    expect(toastError.mock.calls[0][0]).not.toContain("Error: Error");
  });

  it("shows only the active connection's saved queries", async () => {
    routeInvoke({
      list_connections: [connection],
      list_saved_queries: [
        savedQuery(),
        savedQuery({ id: "q2", name: "Other", connection_id: "conn-2" }),
      ],
    });
    useConnectionStore.setState({ activeConnectionId: "conn-1" } as never);

    render(<Sidebar />);

    expect(await screen.findByText("By tenant")).toBeInTheDocument();
    expect(screen.queryByText("Other")).not.toBeInTheDocument();
  });

  it("separates collection-scoped from connection-scoped queries", async () => {
    // Seeding the store directly is not enough: the mount effect reloads saved
    // queries from the backend and replaces whatever was there.
    routeInvoke({
      list_connections: [connection],
      list_saved_queries: [
        savedQuery({ id: "scoped", name: "Scoped query" }),
        savedQuery({ id: "global", name: "Global query", database: null, container: null }),
      ],
    });
    useConnectionStore.setState({ activeConnectionId: "conn-1" } as never);

    render(<Sidebar />);

    expect(await screen.findByText("Scoped query")).toBeInTheDocument();
    expect(screen.getByText("Global query")).toBeInTheDocument();
  });

  it("loads databases when a connection is selected", async () => {
    routeInvoke({
      list_connections: [connection],
      list_databases: [{ id: "orders" }],
      list_saved_queries: [],
    });
    render(<Sidebar />);

    await userEvent.click(await screen.findByText("Primary"));

    await waitFor(() => expect(invocationsOf("list_databases")).toHaveLength(1));
    expect(useConnectionStore.getState().activeConnectionId).toBe("conn-1");
  });

  it("reports a failure to load databases", async () => {
    routeInvoke({
      list_connections: [connection],
      list_saved_queries: [],
      list_databases: () => {
        throw new Error("unreachable");
      },
    });
    render(<Sidebar />);

    await userEvent.click(await screen.findByText("Primary"));

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("unreachable")),
    );
  });
});
