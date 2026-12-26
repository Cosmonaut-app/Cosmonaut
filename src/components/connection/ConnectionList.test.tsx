import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { useConnectionStore } from "@/stores/connectionStore";
import { makeConnection, resetStores, seedConnections } from "@/test/factories";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { ConnectionList } from "./ConnectionList";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...a: unknown[]) => toastSuccess(...a),
    error: (...a: unknown[]) => toastError(...a),
  },
}));

const confirmMock = vi.fn(async () => true);
vi.mock("@tauri-apps/plugin-dialog", () => ({
  confirm: (...args: unknown[]) => confirmMock(...(args as [])),
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
  message: vi.fn(async () => {}),
}));

describe("ConnectionList", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({ list_connections: [], test_connection: true, delete_connection: null });
    resetStores();
    toastSuccess.mockClear();
    toastError.mockClear();
    confirmMock.mockClear();
    confirmMock.mockResolvedValue(true);
  });

  it("reports a confirmation dialog that fails to open", async () => {
    // A dialog rejected by a missing capability permission used to leave the
    // click doing nothing at all — no dialog, no deletion, no error.
    seedConnections([makeConnection()]);
    confirmMock.mockRejectedValueOnce(new Error("dialog.message not allowed"));
    render(<ConnectionList />);

    await userEvent.click(screen.getByRole("button", { name: /delete/i }));

    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("dialog.message not allowed"));
    expect(invocationsOf("delete_connection")).toHaveLength(0);
  });

  it("shows an empty state with no connections", () => {
    render(<ConnectionList />);
    expect(screen.getByText(/no saved connections/i)).toBeInTheDocument();
  });

  it("lists saved connections with their endpoints", () => {
    seedConnections([makeConnection(), makeConnection({ id: "c2", name: "Secondary" })]);
    render(<ConnectionList />);

    expect(screen.getByText("Primary")).toBeInTheDocument();
    expect(screen.getByText("Secondary")).toBeInTheDocument();
  });

  it("marks connections that have Always Encrypted configured", () => {
    seedConnections([
      makeConnection({
        decryption_profile: { auth_method: "azureCli", key_vault_key_id: "https://v/keys/k" },
      }),
    ]);
    render(<ConnectionList />);

    expect(screen.getByText(/AE|encrypted/i)).toBeInTheDocument();
  });

  it("reports a successful connection test", async () => {
    seedConnections([makeConnection()]);
    render(<ConnectionList />);

    const testButton = screen.getAllByRole("button")[0];
    await userEvent.click(testButton);

    expect(invocationsOf("test_connection")).toHaveLength(1);
  });

  it("puts a connection into edit mode", async () => {
    seedConnections([makeConnection()]);
    render(<ConnectionList />);

    const buttons = screen.getAllByRole("button");
    // Edit is the pencil control between test and delete.
    await userEvent.click(buttons[1]);

    expect(useConnectionStore.getState().editingConnection?.id).toBe("conn-1");
  });
});
