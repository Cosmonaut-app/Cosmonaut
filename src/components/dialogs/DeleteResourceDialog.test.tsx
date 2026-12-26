import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { DeleteResourceDialog } from "./DeleteResourceDialog";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...a: unknown[]) => toastSuccess(...a),
    error: (...a: unknown[]) => toastError(...a),
  },
}));

function renderDialog(props: Partial<React.ComponentProps<typeof DeleteResourceDialog>> = {}) {
  const onOpenChange = vi.fn();
  const onComplete = vi.fn();
  render(
    <DeleteResourceDialog
      mode="container"
      connectionId="conn-1"
      database="orders"
      container="items"
      open
      onOpenChange={onOpenChange}
      onComplete={onComplete}
      {...props}
    />,
  );
  return { onOpenChange, onComplete };
}

const confirmButton = () => screen.getByRole("button", { name: "Delete" });

describe("DeleteResourceDialog", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({ delete_container_resource: null, delete_database_resource: null });
    toastSuccess.mockClear();
    toastError.mockClear();
  });

  it("requires the exact resource name before enabling deletion", async () => {
    renderDialog();
    expect(confirmButton()).toBeDisabled();

    await userEvent.type(screen.getByRole("textbox"), "wrong");
    expect(confirmButton()).toBeDisabled();
  });

  it("enables deletion once the name matches exactly", async () => {
    renderDialog();
    await userEvent.type(screen.getByRole("textbox"), "items");
    expect(confirmButton()).toBeEnabled();
  });

  it("deletes a container and reports completion", async () => {
    const { onComplete } = renderDialog();
    await userEvent.type(screen.getByRole("textbox"), "items");
    await userEvent.click(confirmButton());

    expect(invocationsOf("delete_container_resource")).toHaveLength(1);
    expect(onComplete).toHaveBeenCalled();
    expect(toastSuccess).toHaveBeenCalledWith(expect.stringContaining("items"));
  });

  it("deletes a database when in database mode", async () => {
    renderDialog({ mode: "database" });
    await userEvent.type(screen.getByRole("textbox"), "orders");
    await userEvent.click(confirmButton());

    expect(invocationsOf("delete_database_resource")).toHaveLength(1);
    expect(invocationsOf("delete_container_resource")).toHaveLength(0);
  });

  it("keeps the dialog open when deletion fails", async () => {
    routeInvoke({
      delete_container_resource: () => {
        throw new Error("container in use");
      },
    });
    const { onComplete } = renderDialog();
    await userEvent.type(screen.getByRole("textbox"), "items");
    await userEvent.click(confirmButton());

    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("container in use"));
    expect(onComplete).not.toHaveBeenCalled();
  });
});
