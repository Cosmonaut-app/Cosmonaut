import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { makeConnection, resetStores } from "@/test/factories";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { ConnectionForm } from "./ConnectionForm";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccess(...args),
    error: (...args: unknown[]) => toastError(...args),
  },
}));

function renderForm(connection?: ReturnType<typeof makeConnection>) {
  const onDone = vi.fn();
  render(<ConnectionForm connection={connection} onDone={onDone} />);
  return { onDone };
}

// Fields are targeted by their stable ids; several share similar placeholders.
const field = (id: string) => document.getElementById(id) as HTMLInputElement;
const nameField = () => field("conn-name");
const endpointField = () => field("conn-endpoint");
const keyField = () => field("conn-key");

describe("ConnectionForm", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({ list_connections: [], list_cosmos_accounts_via_azure_cli: [] });
    resetStores();
    toastSuccess.mockClear();
    toastError.mockClear();
  });

  it("requires a name and endpoint before saving", async () => {
    renderForm();

    await userEvent.click(screen.getByRole("button", { name: /save|add/i }));

    expect(toastError).toHaveBeenCalledWith(expect.stringMatching(/name and endpoint/i));
    expect(invocationsOf("save_connection")).toHaveLength(0);
  });

  it("fills in the emulator endpoint and well-known key", async () => {
    renderForm();

    await userEvent.click(screen.getByRole("button", { name: /use emulator/i }));

    expect(endpointField().value).toBe("https://localhost:8081/");
    expect(keyField().value).toMatch(/^C2y6yDjf5/);
    expect(nameField().value).toBe("Local Emulator");
  });

  it("keeps a name the user already typed when filling emulator defaults", async () => {
    renderForm();

    await userEvent.type(nameField(), "My Emulator");
    await userEvent.click(screen.getByRole("button", { name: /use emulator/i }));

    expect(nameField().value).toBe("My Emulator");
    expect(endpointField().value).toBe("https://localhost:8081/");
  });

  it("saves an emulator connection filled from the shortcut", async () => {
    routeInvoke({
      save_connection: makeConnection(),
      list_connections: [makeConnection()],
      list_cosmos_accounts_via_azure_cli: [],
    });
    const { onDone } = renderForm();

    await userEvent.click(screen.getByRole("button", { name: /use emulator/i }));
    await userEvent.click(screen.getByRole("button", { name: /save|add/i }));

    await waitFor(() => expect(invocationsOf("save_connection")).toHaveLength(1));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith("saved"));
  });

  it("offers the emulator shortcut only for key auth", async () => {
    renderForm();

    expect(screen.getByRole("button", { name: /use emulator/i })).toBeInTheDocument();

    await userEvent.click(screen.getByLabelText(/authentication/i));
    await userEvent.click(screen.getByRole("option", { name: /entra id/i }));

    expect(screen.queryByRole("button", { name: /use emulator/i })).not.toBeInTheDocument();
  });

  it("requires an account key for a new key-auth connection", async () => {
    renderForm();

    await userEvent.type(nameField(), "Primary");
    await userEvent.type(endpointField(), "https://a.documents.azure.com:443/");
    await userEvent.click(screen.getByRole("button", { name: /save|add/i }));

    expect(toastError).toHaveBeenCalledWith(expect.stringMatching(/account key is required/i));
    expect(invocationsOf("save_connection")).toHaveLength(0);
  });

  it("saves a valid key-auth connection and reports completion", async () => {
    routeInvoke({
      save_connection: makeConnection(),
      list_connections: [makeConnection()],
      list_cosmos_accounts_via_azure_cli: [],
    });
    const { onDone } = renderForm();

    await userEvent.type(nameField(), "Primary");
    await userEvent.type(endpointField(), "https://a.documents.azure.com:443/");
    await userEvent.type(keyField(), "secret-key");
    await userEvent.click(screen.getByRole("button", { name: /save|add/i }));

    await waitFor(() => expect(invocationsOf("save_connection")).toHaveLength(1));
    await waitFor(() => expect(onDone).toHaveBeenCalledWith("saved"));
  });

  it("allows an existing connection to be saved without re-entering the key", async () => {
    routeInvoke({
      save_connection: makeConnection(),
      list_connections: [makeConnection()],
      list_cosmos_accounts_via_azure_cli: [],
    });
    const { onDone } = renderForm(makeConnection({ name: "Existing" }));

    await userEvent.click(screen.getByRole("button", { name: /save|update/i }));

    await waitFor(() => expect(invocationsOf("save_connection")).toHaveLength(1));
    expect(onDone).toHaveBeenCalledWith("saved");
  });

  it("reports a save failure and leaves the form open", async () => {
    routeInvoke({
      save_connection: () => {
        throw new Error("endpoint unreachable");
      },
      list_connections: [],
      list_cosmos_accounts_via_azure_cli: [],
    });
    const { onDone } = renderForm(makeConnection());

    await userEvent.click(screen.getByRole("button", { name: /save|update/i }));

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("endpoint unreachable")),
    );
    expect(onDone).not.toHaveBeenCalledWith("saved");
  });

  it("hides the account key field under Entra ID", async () => {
    renderForm();

    expect(keyField()).toBeInTheDocument();
    await userEvent.click(screen.getByRole("combobox"));
    await userEvent.click(screen.getByRole("option", { name: /entra id/i }));

    // No key is collected or stored for an RBAC connection.
    await waitFor(() => expect(keyField()).toBeNull());
  });

  it("saves an Entra ID connection without a key", async () => {
    routeInvoke({
      save_connection_via_azure_cli: makeConnection({ auth_mode: "entra_id" }),
      list_connections: [makeConnection({ auth_mode: "entra_id" })],
      list_cosmos_accounts_via_azure_cli: [],
    });
    const { onDone } = renderForm();

    await userEvent.type(nameField(), "RBAC");
    await userEvent.click(screen.getByRole("combobox"));
    await userEvent.click(screen.getByRole("option", { name: /entra id/i }));
    await userEvent.type(endpointField(), "https://a.documents.azure.com:443/");
    await userEvent.click(screen.getByRole("button", { name: /save|add/i }));

    await waitFor(() => expect(invocationsOf("save_connection_via_azure_cli")).toHaveLength(1));
    expect(invocationsOf("save_connection_via_azure_cli")[0]).toMatchObject({
      authMode: "entra_id",
      useSecondaryKey: false,
    });
    await waitFor(() => expect(onDone).toHaveBeenCalledWith("saved"));
  });

  it("does not demand an account key when the mode is Entra ID", async () => {
    renderForm();

    await userEvent.type(nameField(), "RBAC");
    await userEvent.click(screen.getByRole("combobox"));
    await userEvent.click(screen.getByRole("option", { name: /entra id/i }));
    await userEvent.type(endpointField(), "https://a.documents.azure.com:443/");
    await userEvent.click(screen.getByRole("button", { name: /save|add/i }));

    expect(toastError).not.toHaveBeenCalledWith(expect.stringMatching(/account key is required/i));
  });

  it("opens an existing Entra ID connection in Entra ID mode", async () => {
    renderForm(makeConnection({ auth_mode: "entra_id" }));

    // The stored mode drives the form, so an edit cannot silently downgrade
    // an RBAC connection to key auth.
    expect(keyField()).toBeNull();
  });

  it("offers Cancel only when editing an existing connection", async () => {
    // A brand-new connection is dismissed by closing the dialog, so the form
    // itself renders no Cancel affordance.
    renderForm();
    expect(screen.queryByText("Cancel")).not.toBeInTheDocument();
  });

  it("cancels an edit without saving", async () => {
    const { onDone } = renderForm(makeConnection());

    await userEvent.click(screen.getByText("Cancel"));

    expect(onDone).toHaveBeenCalledWith("cancelled");
    expect(invocationsOf("save_connection")).toHaveLength(0);
  });
});
