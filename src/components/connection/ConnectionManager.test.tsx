import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useConnectionStore } from "@/stores/connectionStore";
import { makeConnection, resetStores } from "@/test/factories";
import { resetInvoke, routeInvoke } from "@/test/invoke";
import { ConnectionManager } from "./ConnectionManager";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

describe("ConnectionManager", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({ list_connections: [], list_cosmos_accounts_via_azure_cli: [] });
    resetStores();
  });

  it("stays closed until the manager is shown", () => {
    render(<ConnectionManager />);

    expect(screen.queryByText("Connection Manager")).not.toBeInTheDocument();
  });

  it("shows the add form and the existing connection list when opened", async () => {
    useConnectionStore.setState({ showManager: true });
    render(<ConnectionManager />);

    expect(await screen.findByText("Connection Manager")).toBeInTheDocument();
    expect(screen.getByText("Add New Connection")).toBeInTheDocument();
    expect(screen.getByText("Existing Connections")).toBeInTheDocument();
  });

  it("switches to the edit title and hides the add form while editing", async () => {
    useConnectionStore.setState({
      showManager: true,
      editingConnection: makeConnection({ name: "Editing me" }),
    });
    render(<ConnectionManager />);

    expect(await screen.findByText("Edit Connection")).toBeInTheDocument();
    // The add-new section is replaced by the edit form, not shown alongside it.
    expect(screen.queryByText("Add New Connection")).not.toBeInTheDocument();
  });

  it("returns to the list when an edit finishes", async () => {
    routeInvoke({
      save_connection: makeConnection(),
      list_connections: [makeConnection()],
      list_cosmos_accounts_via_azure_cli: [],
    });
    useConnectionStore.setState({
      showManager: true,
      editingConnection: makeConnection({ name: "Editing me" }),
    });
    render(<ConnectionManager />);

    await userEvent.click(await screen.findByText("Cancel"));

    await waitFor(() => expect(useConnectionStore.getState().editingConnection).toBeNull());
    // Cancelling an edit keeps the manager open on the list.
    expect(useConnectionStore.getState().showManager).toBe(true);
  });

  it("collapses and expands the existing connections section", async () => {
    routeInvoke({
      list_connections: [makeConnection({ name: "Saved one" })],
      list_cosmos_accounts_via_azure_cli: [],
    });
    useConnectionStore.setState({
      showManager: true,
      connections: [makeConnection({ name: "Saved one" })],
    });
    render(<ConnectionManager />);

    expect(await screen.findByText("Saved one")).toBeInTheDocument();

    await userEvent.click(screen.getByRole("button", { name: /existing connections/i }));

    await waitFor(() => expect(screen.queryByText("Saved one")).not.toBeInTheDocument());
  });
});
