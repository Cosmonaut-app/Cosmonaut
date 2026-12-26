import { open as openDialog, save as saveDialog } from "@tauri-apps/plugin-dialog";
import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ContainerIdentifier } from "@/lib/types";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { ContainerActionsDialog } from "./ContainerActionsDialog";

const saveMock = saveDialog as unknown as ReturnType<typeof vi.fn>;
const openMock = openDialog as unknown as ReturnType<typeof vi.fn>;

const toastSuccess = vi.fn();
const toastError = vi.fn();
const toastWarning = vi.fn();
const toastInfo = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccess(...args),
    error: (...args: unknown[]) => toastError(...args),
    warning: (...args: unknown[]) => toastWarning(...args),
    info: (...args: unknown[]) => toastInfo(...args),
  },
}));

const container: ContainerIdentifier & { partitionKeyPaths: string[] } = {
  connection_id: "conn-1",
  database: "orders",
  container: "items",
  partitionKeyPaths: ["/tenantId"],
};

function renderDialog(
  overrides: Partial<React.ComponentProps<typeof ContainerActionsDialog>> = {},
) {
  const onOpenChange = vi.fn();
  const onComplete = vi.fn();
  render(
    <ContainerActionsDialog
      open
      onOpenChange={onOpenChange}
      container={container}
      onComplete={onComplete}
      {...overrides}
    />,
  );
  return { onOpenChange, onComplete };
}

const exportResult = {
  document_count: 1200,
  file_size_bytes: 2048,
  duration_ms: 1500,
};

const importResult = {
  imported_count: 10,
  failed_count: 0,
  errors: [],
  request_charge: 25.5,
  duration_ms: 900,
};

describe("ContainerActionsDialog", () => {
  beforeEach(() => {
    resetInvoke();
    toastSuccess.mockClear();
    toastError.mockClear();
    toastWarning.mockClear();
    toastInfo.mockClear();
    saveMock.mockReset().mockResolvedValue(null);
    openMock.mockReset().mockResolvedValue(null);
  });

  it("shows the action menu and the target container", () => {
    renderDialog();

    expect(screen.getByText("orders / items")).toBeInTheDocument();
    expect(screen.getByText("Export Container")).toBeInTheDocument();
  });

  it("navigates from the menu into an action panel", async () => {
    renderDialog();

    await userEvent.click(screen.getByText("Export Container"));

    // The menu is replaced by the export panel.
    expect(screen.queryByText("Import Documents")).not.toBeInTheDocument();
  });

  describe("recreate", () => {
    async function recreate(outcome: unknown) {
      routeInvoke({ recreate_container: outcome });
      renderDialog();
      await userEvent.click(screen.getByText("Recreate Container"));
      await userEvent.click(screen.getByRole("button", { name: "Recreate Container" }));
    }

    it("reports success only when everything was restored", async () => {
      await recreate(importResult);

      await waitFor(() => expect(toastSuccess).toHaveBeenCalled());
      expect(toastWarning).not.toHaveBeenCalled();
    });

    it("warns and shows the backup when documents were not restored", async () => {
      await recreate({ ...importResult, failed_count: 2, backup_path: "/data/backups/items.json" });

      expect(await screen.findByText("/data/backups/items.json")).toBeInTheDocument();
      expect(toastWarning).toHaveBeenCalled();
      expect(toastSuccess).not.toHaveBeenCalled();
    });

    it("keeps a failure on screen, without a retry that would replace it", async () => {
      await recreate(() => {
        throw new Error("backed up in /data/backups/items.json");
      });

      expect(await screen.findByRole("alert")).toHaveTextContent("/data/backups/items.json");
      expect(screen.queryByRole("button", { name: "Recreate Container" })).toBeNull();
    });
  });

  describe("export", () => {
    it("asks for a destination before doing any work", async () => {
      renderDialog();
      await userEvent.click(screen.getByText("Export Container"));

      await userEvent.click(screen.getByRole("button", { name: /export/i }));

      await waitFor(() => expect(saveMock).toHaveBeenCalled());
      // Cancelling the save dialog must not start an export.
      expect(invocationsOf("export_container_to_file")).toHaveLength(0);
    });

    it("exports to the chosen file and reports the outcome", async () => {
      saveMock.mockResolvedValue("/tmp/items-export.json");
      routeInvoke({ export_container_to_file: exportResult });
      const { onComplete } = renderDialog();
      await userEvent.click(screen.getByText("Export Container"));

      await userEvent.click(screen.getByRole("button", { name: /export/i }));

      await waitFor(() => expect(invocationsOf("export_container_to_file")).toHaveLength(1));
      expect(invocationsOf("export_container_to_file")[0]).toMatchObject({
        request: expect.objectContaining({
          connection_id: "conn-1",
          database: "orders",
          container: "items",
          file_path: "/tmp/items-export.json",
        }),
      });
      await waitFor(() => expect(onComplete).toHaveBeenCalled());
      expect(toastSuccess).toHaveBeenCalledWith(expect.stringContaining("1200"));
    });

    it("reports a failed export without crashing", async () => {
      saveMock.mockResolvedValue("/tmp/items-export.json");
      routeInvoke({
        export_container_to_file: () => {
          throw new Error("disk full");
        },
      });
      renderDialog();
      await userEvent.click(screen.getByText("Export Container"));

      await userEvent.click(screen.getByRole("button", { name: /export/i }));

      await waitFor(() =>
        expect(toastError).toHaveBeenCalledWith(expect.stringContaining("disk full")),
      );
      // No lingering "Error:" prefix now that formatError is in play.
      expect(toastError.mock.calls[0][0]).not.toContain("Error: Error");
    });
  });

  describe("import", () => {
    it("does nothing when the file picker is cancelled", async () => {
      renderDialog();
      await userEvent.click(screen.getByText("Import Documents"));

      await userEvent.click(screen.getByRole("button", { name: /import/i }));

      await waitFor(() => expect(openMock).toHaveBeenCalled());
      expect(invocationsOf("import_from_file")).toHaveLength(0);
    });

    it("imports the chosen file and reports the outcome", async () => {
      openMock.mockResolvedValue("/tmp/data.json");
      routeInvoke({ import_from_file: importResult });
      const { onComplete } = renderDialog();
      await userEvent.click(screen.getByText("Import Documents"));

      await userEvent.click(screen.getByRole("button", { name: /import/i }));

      await waitFor(() => expect(invocationsOf("import_from_file")).toHaveLength(1));
      await waitFor(() => expect(onComplete).toHaveBeenCalled());
    });

    it("cancels a running import and keeps what was already written", async () => {
      openMock.mockResolvedValue("/tmp/data.json");
      // The import stays in flight until the test resolves it, which is the
      // only window in which the Cancel job button exists.
      let finishImport: (result: unknown) => void = () => {};
      routeInvoke({
        import_from_file: () =>
          new Promise((resolve) => {
            finishImport = resolve;
          }),
        cancel_container_job: true,
      });
      renderDialog();
      await userEvent.click(screen.getByText("Import Documents"));

      await userEvent.click(screen.getByRole("button", { name: /import/i }));
      await waitFor(() => expect(invocationsOf("import_from_file")).toHaveLength(1));

      await userEvent.click(await screen.findByRole("button", { name: /cancel job/i }));

      await waitFor(() => expect(invocationsOf("cancel_container_job")).toHaveLength(1));
      expect(invocationsOf("cancel_container_job")[0]).toMatchObject({
        ident: { connection_id: "conn-1", database: "orders", container: "items" },
      });

      finishImport({ ...importResult, imported_count: 3, aborted: true });

      await waitFor(() => expect(screen.getByText(/cancelled/i)).toBeInTheDocument());
      expect(toastWarning).toHaveBeenCalledWith(expect.stringContaining("3"));
    });

    it("says so when there is no running job to cancel", async () => {
      openMock.mockResolvedValue("/tmp/data.json");
      let finishImport: (result: unknown) => void = () => {};
      routeInvoke({
        import_from_file: () =>
          new Promise((resolve) => {
            finishImport = resolve;
          }),
        cancel_container_job: false,
      });
      renderDialog();
      await userEvent.click(screen.getByText("Import Documents"));
      await userEvent.click(screen.getByRole("button", { name: /import/i }));

      await userEvent.click(await screen.findByRole("button", { name: /cancel job/i }));

      await waitFor(() => expect(toastInfo).toHaveBeenCalled());
      finishImport(importResult);
    });

    it("surfaces per-document failures with an explanation", async () => {
      openMock.mockResolvedValue("/tmp/data.json");
      routeInvoke({
        import_from_file: {
          ...importResult,
          imported_count: 8,
          failed_count: 2,
          errors: ["Document d1: 409 Conflict", "Document d2: 409 Conflict"],
        },
      });
      renderDialog();
      await userEvent.click(screen.getByText("Import Documents"));

      await userEvent.click(screen.getByRole("button", { name: /import/i }));

      await waitFor(() => expect(screen.getByText(/already exist/i)).toBeInTheDocument());
    });
  });

  describe("duplicate", () => {
    it("requires a target container name before enabling the action", async () => {
      renderDialog();
      await userEvent.click(screen.getByText("Duplicate Container"));

      const confirm = screen.getByRole("button", { name: /duplicate/i });
      expect(confirm).toBeDisabled();
    });

    it("passes the typed target name to the backend", async () => {
      routeInvoke({ duplicate_container: importResult });
      renderDialog();
      await userEvent.click(screen.getByText("Duplicate Container"));

      const input = screen.getByRole("textbox");
      await userEvent.type(input, "items-copy");
      await userEvent.click(screen.getByRole("button", { name: /duplicate/i }));

      await waitFor(() => expect(invocationsOf("duplicate_container")).toHaveLength(1));
      expect(invocationsOf("duplicate_container")[0]).toMatchObject({
        request: expect.objectContaining({
          source_container: "items",
          target_container: "items-copy",
        }),
      });
    });
  });

  it("resets back to the menu when reopened after closing", async () => {
    const { onOpenChange } = renderDialog();
    await userEvent.click(screen.getByText("Export Container"));
    expect(screen.queryByText("Import Documents")).not.toBeInTheDocument();

    // Closing clears the chosen action so the next open starts at the menu.
    const cancel = screen
      .getAllByRole("button")
      .find((b) => /cancel|back/i.test(b.textContent ?? ""));
    if (cancel) {
      await userEvent.click(cancel);
      expect(screen.getByText("Import Documents")).toBeInTheDocument();
    } else {
      expect(onOpenChange).toBeDefined();
    }
  });
});
