import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { failCommand, invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { CreateResourceDialog } from "./CreateResourceDialog";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...a: unknown[]) => toastSuccess(...a),
    error: (...a: unknown[]) => toastError(...a),
  },
}));

function renderDialog(props: Partial<React.ComponentProps<typeof CreateResourceDialog>> = {}) {
  const onOpenChange = vi.fn();
  const onComplete = vi.fn();
  render(
    <CreateResourceDialog
      mode="database"
      connectionId="conn-1"
      open
      onOpenChange={onOpenChange}
      onComplete={onComplete}
      {...props}
    />,
  );
  return { onOpenChange, onComplete };
}

const shareLabel = "Share throughput across containers";

beforeEach(() => {
  resetInvoke();
  routeInvoke({
    create_database: { id: "orders" },
    create_container: { id: "items", partition_key_paths: ["/pk"] },
  });
});

describe("CreateResourceDialog — database", () => {
  it("creates without throughput when sharing is not enabled", async () => {
    const user = userEvent.setup();
    renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders");
    expect(screen.queryByLabelText("Maximum RU/s")).not.toBeInTheDocument();
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_database")).toEqual([
      { request: { connection_id: "conn-1", database: "orders", throughput: undefined } },
    ]);
  });

  it("sends shared autoscale throughput when the box is checked", async () => {
    const user = userEvent.setup();
    renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders");
    await user.click(screen.getByLabelText(shareLabel));
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_database")).toEqual([
      {
        request: {
          connection_id: "conn-1",
          database: "orders",
          throughput: { type: "autoscale", max_rus: 4000 },
        },
      },
    ]);
  });

  it("sends shared manual throughput at the entered RU/s", async () => {
    const user = userEvent.setup();
    renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders");
    await user.click(screen.getByLabelText(shareLabel));
    await user.click(screen.getByRole("radio", { name: "manual" }));
    const required = screen.getByLabelText("Required RU/s");
    await user.clear(required);
    await user.type(required, "1000");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_database")).toEqual([
      {
        request: {
          connection_id: "conn-1",
          database: "orders",
          throughput: { type: "manual", rus: 1000 },
        },
      },
    ]);
  });

  it("blocks the submit while the throughput is invalid", async () => {
    const user = userEvent.setup();
    renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders");
    await user.click(screen.getByLabelText(shareLabel));
    const maximum = screen.getByLabelText("Maximum RU/s");
    await user.clear(maximum);
    await user.type(maximum, "500");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_database")).toHaveLength(0);
    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("at least 1,000"));
  });

  it("ignores throughput edits once sharing is unchecked again", async () => {
    const user = userEvent.setup();
    renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders");
    await user.click(screen.getByLabelText(shareLabel));
    const maximum = screen.getByLabelText("Maximum RU/s");
    await user.clear(maximum);
    await user.type(maximum, "500");
    await user.click(screen.getByLabelText(shareLabel));
    await user.click(screen.getByRole("button", { name: "Create" }));

    // An invalid value left behind by a since-unchecked section must not block a
    // database that is being created without shared throughput.
    expect(invocationsOf("create_database")).toEqual([
      { request: { connection_id: "conn-1", database: "orders", throughput: undefined } },
    ]);
  });

  it("submits on Enter from the name field", async () => {
    const user = userEvent.setup();
    renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders{Enter}");

    await waitFor(() => expect(invocationsOf("create_database")).toHaveLength(1));
  });

  it("resets the form and closes on cancel", async () => {
    const user = userEvent.setup();
    const { onOpenChange } = renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders");
    await user.click(screen.getByLabelText(shareLabel));
    await user.click(screen.getByRole("button", { name: "Cancel" }));

    expect(onOpenChange).toHaveBeenCalledWith(false);
    expect(invocationsOf("create_database")).toHaveLength(0);
  });

  it("keeps the dialog open when the create fails", async () => {
    const user = userEvent.setup();
    const { onOpenChange, onComplete } = renderDialog();

    await user.type(screen.getByLabelText("Database Name"), "orders");
    failCommand("create_database", "database already exists");
    await user.click(screen.getByRole("button", { name: "Create" }));

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("database already exists")),
    );
    expect(onComplete).not.toHaveBeenCalled();
    expect(onOpenChange).not.toHaveBeenCalled();
    expect(screen.getByLabelText("Database Name")).toHaveValue("orders");
  });

  it("still requires a name", async () => {
    const user = userEvent.setup();
    renderDialog();

    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_database")).toHaveLength(0);
    expect(toastError).toHaveBeenCalledWith("Database name is required");
  });
});

describe("CreateResourceDialog — container", () => {
  it("provisions dedicated throughput when opted in", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: "orders" });

    await user.type(screen.getByLabelText("Container Name"), "items");
    await user.click(screen.getByLabelText("Provision dedicated throughput"));
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_container")).toEqual([
      {
        request: {
          connection_id: "conn-1",
          database: "orders",
          container: "items",
          partition_key_paths: ["/id"],
          throughput: { type: "autoscale", max_rus: 4000 },
        },
      },
    ]);
  });

  it("adds, edits and removes hierarchical partition keys", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: "orders" });

    await user.type(screen.getByLabelText("Container Name"), "items");
    const firstKey = screen.getByDisplayValue("/id");
    await user.clear(firstKey);
    await user.type(firstKey, "/tenantId");

    await user.click(screen.getByRole("button", { name: /Add hierarchical key/ }));
    const secondKey = screen.getByDisplayValue("/");
    await user.type(secondKey, "userId");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(
      (invocationsOf("create_container")[0] as { request: { partition_key_paths: string[] } })
        .request.partition_key_paths,
    ).toEqual(["/tenantId", "/userId"]);
  });

  it("drops a hierarchical key again, keeping the last one", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: "orders" });

    await user.type(screen.getByLabelText("Container Name"), "items");
    await user.click(screen.getByRole("button", { name: /Add hierarchical key/ }));
    // The remove buttons only appear once a second key exists.
    const removeButtons = screen.getAllByRole("button", { name: "" });
    await user.click(removeButtons[removeButtons.length - 1]);
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(
      (invocationsOf("create_container")[0] as { request: { partition_key_paths: string[] } })
        .request.partition_key_paths,
    ).toEqual(["/id"]);
  });

  it("rejects a partition key path that does not start with a slash", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: "orders" });

    await user.type(screen.getByLabelText("Container Name"), "items");
    const key = screen.getByDisplayValue("/id");
    await user.clear(key);
    await user.type(key, "tenantId");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_container")).toHaveLength(0);
    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("must start with '/'"));
  });

  it("rejects a partition key path with no field after the slash", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: "orders" });

    await user.type(screen.getByLabelText("Container Name"), "items");
    const key = screen.getByDisplayValue("/id");
    await user.clear(key);
    await user.type(key, "/");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_container")).toHaveLength(0);
    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("field name after '/'"));
  });

  it("requires a container name", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: "orders" });

    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_container")).toHaveLength(0);
    expect(toastError).toHaveBeenCalledWith("Container name is required");
  });

  it("reports a missing database instead of calling the backend", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: undefined });

    await user.type(screen.getByLabelText("Container Name"), "items");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_container")).toHaveLength(0);
    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(
        expect.stringContaining("Database name is required to create a container."),
      ),
    );
  });

  it("omits throughput so the container inherits the database's shared offer", async () => {
    const user = userEvent.setup();
    renderDialog({ mode: "container", database: "orders" });

    await user.type(screen.getByLabelText("Container Name"), "items");
    await user.click(screen.getByRole("button", { name: "Create" }));

    expect(invocationsOf("create_container")).toEqual([
      {
        request: {
          connection_id: "conn-1",
          database: "orders",
          container: "items",
          partition_key_paths: ["/id"],
          throughput: undefined,
        },
      },
    ]);
  });
});
