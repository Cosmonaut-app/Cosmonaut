import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ContainerSettings } from "@/lib/types";
import { useExplorerStore } from "@/stores/explorerStore";
import { makeConnection, resetStores } from "@/test/factories";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { DatabaseTree } from "./DatabaseTree";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

const containerSettings: ContainerSettings = {
  id: "items",
  partition_key_paths: ["/tenantId"],
  default_ttl: null,
  client_encryption_policy: null,
  partition_key_kind: "Hash",
  partition_key_version: 2,
  geospatial_type: "geography",
};

/** Seeds one expanded database holding one container. */
function seedTree() {
  useExplorerStore.setState({
    databases: {
      "conn-1": [
        {
          info: { id: "orders" },
          isExpanded: true,
          isLoading: false,
          containers: [
            { id: "items", partition_key_paths: ["/tenantId"], client_encryption_policy: null },
          ],
        },
      ],
    },
  } as never);
}

function renderTree() {
  render(<DatabaseTree connection={makeConnection()} isActive onConnect={vi.fn()} />);
}

beforeEach(() => {
  resetInvoke();
  resetStores();
  useExplorerStore.setState({ databases: {}, selectedContainer: null } as never);
  routeInvoke({ get_container_settings: containerSettings });
  seedTree();
});

describe("DatabaseTree container menu", () => {
  it("opens the container settings dialog from the context menu", async () => {
    const user = userEvent.setup();
    renderTree();

    fireEvent.contextMenu(screen.getByText("items"));
    await user.click(await screen.findByText("Container Settings..."));

    await waitFor(() => expect(invocationsOf("get_container_settings")).toHaveLength(1));
    expect(invocationsOf("get_container_settings")).toEqual([
      { ident: { connection_id: "conn-1", database: "orders", container: "items" } },
    ]);
    expect(await screen.findByText("Container Settings")).toBeInTheDocument();
  });

  it("opens the usage dialog from the context menu", async () => {
    const user = userEvent.setup();
    renderTree();

    fireEvent.contextMenu(screen.getByText("items"));
    await user.click(await screen.findByText("View Usage..."));

    expect(await screen.findByRole("dialog")).toBeInTheDocument();
  });

  it("closes the settings dialog again without touching the backend further", async () => {
    const user = userEvent.setup();
    renderTree();

    fireEvent.contextMenu(screen.getByText("items"));
    await user.click(await screen.findByText("Container Settings..."));
    await screen.findByRole("dialog");

    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
    expect(invocationsOf("get_container_settings")).toHaveLength(1);
  });
});

describe("DatabaseTree database and connection menus", () => {
  it("reviews the database configuration", async () => {
    const user = userEvent.setup();
    renderTree();

    fireEvent.contextMenu(screen.getByText("orders"));
    await user.click(await screen.findByText("Review Configuration..."));

    await waitFor(() =>
      expect(invocationsOf("review_database_configuration")).toEqual([
        { connectionId: "conn-1", database: "orders" },
      ]),
    );
  });

  it("opens the account dashboard", async () => {
    const user = userEvent.setup();
    renderTree();

    fireEvent.contextMenu(screen.getByText("Primary"));
    await user.click(await screen.findByText("Account Dashboard..."));

    await waitFor(() => expect(invocationsOf("get_account_dashboard")).toHaveLength(1));
  });

  it.each([
    ["Primary", "New Database..."],
    ["orders", "New Container..."],
    ["orders", "Delete Database..."],
    ["items", "Delete Container..."],
    ["orders", "View Usage..."],
  ])("opens and closes %s → %s", async (target, entry) => {
    const user = userEvent.setup();
    renderTree();

    fireEvent.contextMenu(screen.getByText(target));
    await user.click(await screen.findByText(entry));
    await screen.findByRole("dialog");

    await user.keyboard("{Escape}");

    await waitFor(() => expect(screen.queryByRole("dialog")).not.toBeInTheDocument());
  });
});
