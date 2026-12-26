import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it } from "vitest";
import type { ConnectionInfo } from "@/lib/types";
import { useConnectionStore } from "@/stores/connectionStore";
import { useExplorerStore } from "@/stores/explorerStore";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { Onboarding } from "./Onboarding";

const sample: ConnectionInfo = {
  id: "cosmonaut-sample-connection",
  name: "Sample data (read-only)",
  endpoint: "https://sample.cosmonaut.local/",
  auth_mode: "key",
  decryption_profile: null,
  azure_resource: null,
};

function resetStores(): void {
  localStorage.clear();
  useConnectionStore.setState({
    connections: [],
    activeConnectionId: null,
    isLoading: false,
    hasLoaded: false,
    showManager: false,
    editingConnection: null,
  });
  useExplorerStore.setState({ databases: {} } as never);
}

describe("Onboarding", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
  });

  it("stays hidden until connections have loaded", () => {
    render(<Onboarding />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("welcomes an empty install once connections have loaded", () => {
    useConnectionStore.setState({ hasLoaded: true } as never);
    render(<Onboarding />);
    expect(screen.getByText(/welcome to cosmonaut/i)).toBeInTheDocument();
  });

  it("does not appear when there is already a connection", () => {
    useConnectionStore.setState({ hasLoaded: true, connections: [sample] } as never);
    render(<Onboarding />);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("opens the connection manager for the Azure CLI path", async () => {
    useConnectionStore.setState({ hasLoaded: true } as never);
    render(<Onboarding />);

    await userEvent.click(screen.getByRole("button", { name: /connect with azure cli/i }));

    expect(useConnectionStore.getState().showManager).toBe(true);
    // Marked complete, so it will not reappear next launch.
    expect(localStorage.getItem("cosmonaut.onboardingComplete")).toBe("true");
  });

  it("adds and activates the sample connection when exploring sample data", async () => {
    useConnectionStore.setState({ hasLoaded: true } as never);
    routeInvoke({
      add_sample_connection: sample,
      list_connections: [sample],
      list_databases: [{ id: "sample-store" }],
    });
    render(<Onboarding />);

    await userEvent.click(screen.getByRole("button", { name: /explore sample data/i }));

    await waitFor(() => {
      expect(invocationsOf("add_sample_connection")).toHaveLength(1);
    });
    expect(useConnectionStore.getState().activeConnectionId).toBe(sample.id);
  });

  it("can be skipped, and stays skipped", async () => {
    useConnectionStore.setState({ hasLoaded: true } as never);
    render(<Onboarding />);

    await userEvent.click(screen.getByRole("button", { name: /skip for now/i }));

    expect(localStorage.getItem("cosmonaut.onboardingComplete")).toBe("true");
    await waitFor(() => {
      expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
    });
  });
});
