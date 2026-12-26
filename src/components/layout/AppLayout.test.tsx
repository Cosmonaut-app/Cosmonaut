import { render, screen, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useConnectionStore } from "@/stores/connectionStore";
import { makeConnection, resetStores } from "@/test/factories";
import { resetInvoke, routeInvoke } from "@/test/invoke";
import { AppLayout } from "./AppLayout";

vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: vi.fn() },
}));

/**
 * The Sidebar lists connections too, so toolbar assertions are scoped to the
 * switcher rather than matching whichever copy the query happens to find.
 *
 * Note: the switcher's dropdown does not open under jsdom once the full layout
 * is assembled (it does in isolation), so the menu's own items are exercised
 * through the connection store instead of by driving the menu here.
 */
function toolbar() {
  const element = document.querySelector<HTMLElement>("[data-tauri-drag-region]");
  if (!element) throw new Error("toolbar not rendered");
  return within(element);
}

describe("AppLayout", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({
      list_connections: [],
      list_cosmos_accounts_via_azure_cli: [],
      list_databases: [],
    });
    resetStores();
  });

  it("opens AI Query settings from the toolbar", async () => {
    routeInvoke({
      list_connections: [],
      list_cosmos_accounts_via_azure_cli: [],
      list_databases: [],
      get_ai_settings: null,
    });
    render(<AppLayout />);

    await userEvent.click(toolbar().getByRole("button", { name: "AI Query settings" }));

    expect(await screen.findByRole("dialog", { name: "AI Query settings" })).toBeInTheDocument();
    expect(await screen.findByLabelText("Endpoint")).toBeInTheDocument();
  });

  it("offers to add a connection when none exist", async () => {
    render(<AppLayout />);

    await userEvent.click(toolbar().getByRole("button", { name: /add connection/i }));

    expect(useConnectionStore.getState().showManager).toBe(true);
  });

  it("reports that no connection is selected yet", () => {
    useConnectionStore.setState({
      connections: [makeConnection()],
      activeConnectionId: null,
    });
    render(<AppLayout />);

    expect(toolbar().getByText("No connection")).toBeInTheDocument();
  });

  it("names the active connection in the switcher", () => {
    useConnectionStore.setState({
      connections: [makeConnection({ name: "Prod" })],
      activeConnectionId: "conn-1",
    });
    render(<AppLayout />);

    expect(toolbar().getByText("Prod")).toBeInTheDocument();
  });

  it("marks connections configured for Always Encrypted", async () => {
    useConnectionStore.setState({
      connections: [
        makeConnection({
          name: "Encrypted",
          decryption_profile: {
            auth_method: "azureCli",
            key_vault_key_id: "https://v/keys/k",
          },
        }),
      ],
      activeConnectionId: "conn-1",
    });
    render(<AppLayout />);

    // The lock rides alongside the connection name in the trigger.
    const trigger = toolbar().getByRole("button", { name: /Encrypted/ });
    expect(trigger.querySelector("svg")).toBeTruthy();
  });
});
