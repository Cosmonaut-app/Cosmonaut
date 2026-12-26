import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it, vi } from "vitest";
import { SavedQueryActionDialog } from "./SavedQueryActionDialog";

function setup(action: React.ComponentProps<typeof SavedQueryActionDialog>["action"]) {
  const onConfirm = vi.fn();
  const onCancel = vi.fn();
  const onRenameChange = vi.fn();
  const view = render(
    <SavedQueryActionDialog
      action={action}
      renameValue="Existing name"
      onRenameChange={onRenameChange}
      onConfirm={onConfirm}
      onCancel={onCancel}
    />,
  );
  return { onConfirm, onCancel, onRenameChange, unmount: view.unmount };
}

describe("SavedQueryActionDialog", () => {
  it("renders nothing when there is no pending action", () => {
    setup(null);
    expect(screen.queryByRole("dialog")).not.toBeInTheDocument();
  });

  it("names the query being deleted and uses a destructive confirm", () => {
    setup({ type: "delete", queryName: "By tenant" });

    expect(screen.getByText("Delete Query")).toBeInTheDocument();
    expect(screen.getByText("By tenant")).toBeInTheDocument();
    expect(screen.getByRole("button", { name: "Delete" })).toBeInTheDocument();
  });

  it("offers a name field only when renaming", () => {
    const { unmount } = setup({ type: "rename", queryName: "By tenant" });
    expect(screen.getByPlaceholderText("Query name")).toHaveValue("Existing name");
    unmount();

    setup({ type: "delete", queryName: "By tenant" });
    expect(screen.queryByPlaceholderText("Query name")).not.toBeInTheDocument();
  });

  it("confirms a rename from the Enter key", async () => {
    const { onConfirm } = setup({ type: "rename", queryName: "By tenant" });

    await userEvent.type(screen.getByPlaceholderText("Query name"), "{Enter}");

    expect(onConfirm).toHaveBeenCalled();
  });

  it("reports rename edits", async () => {
    const { onRenameChange } = setup({ type: "rename", queryName: "By tenant" });

    await userEvent.type(screen.getByPlaceholderText("Query name"), "X");

    expect(onRenameChange).toHaveBeenCalled();
  });

  it("cancels without confirming", async () => {
    const { onCancel, onConfirm } = setup({ type: "delete", queryName: "By tenant" });

    await userEvent.click(screen.getByRole("button", { name: "Cancel" }));

    expect(onCancel).toHaveBeenCalled();
    expect(onConfirm).not.toHaveBeenCalled();
  });
});
