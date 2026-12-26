import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useConnectionStore } from "@/stores/connectionStore";
import { useQueryStore } from "@/stores/queryStore";
import { makeConnection, makeTab, resetStores } from "@/test/factories";
import { resetInvoke, routeInvoke } from "@/test/invoke";
import { MainPanel } from "./MainPanel";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

describe("MainPanel", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({ list_connections: [], list_cosmos_accounts_via_azure_cli: [] });
    resetStores();
  });

  it("welcomes a first-time user with no connections", () => {
    render(<MainPanel />);

    expect(screen.getByText("Welcome to Cosmonaut")).toBeInTheDocument();
    expect(screen.getByText("1. Add connection")).toBeInTheDocument();
  });

  it("opens the connection manager from the first-run call to action", async () => {
    render(<MainPanel />);

    await userEvent.click(screen.getByRole("button", { name: /add your first connection/i }));

    expect(useConnectionStore.getState().showManager).toBe(true);
  });

  it("asks the user to connect once connections exist but none is active", () => {
    useConnectionStore.setState({
      connections: [makeConnection()],
      activeConnectionId: null,
    });
    render(<MainPanel />);

    expect(screen.getByText("Connect to start querying")).toBeInTheDocument();
    // Past the first run, the call to action is retired.
    expect(
      screen.queryByRole("button", { name: /add your first connection/i }),
    ).not.toBeInTheDocument();
  });

  it("asks the user to pick a container once a connection is active", () => {
    useConnectionStore.setState({
      connections: [makeConnection()],
      activeConnectionId: "conn-1",
    });
    render(<MainPanel />);

    expect(screen.getByText("Pick a container to start querying")).toBeInTheDocument();
    expect(screen.getByText("1. Expand a database")).toBeInTheDocument();
  });

  it("shows the editor and results once a tab is open", () => {
    const tab = makeTab();
    useQueryStore.setState({ tabs: [tab], activeTabId: tab.id });
    useConnectionStore.setState({
      connections: [makeConnection()],
      activeConnectionId: "conn-1",
    });
    render(<MainPanel />);

    expect(screen.queryByText("Welcome to Cosmonaut")).not.toBeInTheDocument();
    // The Monaco stand-in from the test setup carries the tab's query.
    expect(screen.getByTestId("monaco-editor")).toHaveValue(tab.query);
  });
});
