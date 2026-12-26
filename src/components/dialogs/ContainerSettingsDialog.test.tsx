import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ContainerSettings } from "@/lib/types";
import { failCommand, invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { ContainerSettingsDialog } from "./ContainerSettingsDialog";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...a: unknown[]) => toastSuccess(...a),
    error: (...a: unknown[]) => toastError(...a),
  },
}));

function settings(overrides: Partial<ContainerSettings> = {}): ContainerSettings {
  return {
    id: "items",
    partition_key_paths: ["/partitionKey"],
    default_ttl: null,
    client_encryption_policy: null,
    partition_key_kind: "Hash",
    partition_key_version: 2,
    geospatial_type: "geography",
    ...overrides,
  };
}

function renderDialog(open = true) {
  const onComplete = vi.fn();
  render(
    <ContainerSettingsDialog
      open={open}
      onOpenChange={vi.fn()}
      container={{ connection_id: "conn-1", database: "orders", container: "items" }}
      onComplete={onComplete}
    />,
  );
  return { onComplete };
}

/** Routes both commands, echoing the saved request back as the service would. */
function routeSettings(initial: ContainerSettings = settings()) {
  routeInvoke({
    get_container_indexing_policy: {
      database: "orders",
      container: "items",
      indexing_policy: { indexingMode: "consistent", automatic: true },
      etag: null,
    },
    get_container_settings: initial,
    update_container_settings: ({ request }: { request: Record<string, unknown> }) => ({
      ...initial,
      default_ttl: request.default_ttl,
      geospatial_type: request.geospatial_type,
    }),
  });
}

beforeEach(() => {
  resetInvoke();
  toastSuccess.mockClear();
  toastError.mockClear();
});

describe("ContainerSettingsDialog", () => {
  it("does not query the backend while closed", () => {
    routeSettings();
    renderDialog(false);

    expect(invocationsOf("get_container_settings")).toHaveLength(0);
  });

  it("shows the stored settings and the partition key note", async () => {
    routeSettings();
    renderDialog();

    expect(await screen.findByRole("radio", { name: "Off" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByRole("radio", { name: "Geography" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.getByText("/partitionKey")).toBeInTheDocument();
    expect(screen.getByText("Non-hierarchically partitioned container.")).toBeInTheDocument();
  });

  it("keeps the indexing policy on its own tab", async () => {
    const user = userEvent.setup();
    routeSettings();
    renderDialog();

    // The settings tab is what opens, so the policy read is not paid for until
    // the user asks for it.
    await screen.findByRole("radio", { name: "Off" });
    expect(invocationsOf("get_container_indexing_policy")).toHaveLength(0);

    await user.click(screen.getByRole("tab", { name: "Indexing Policy" }));

    expect(await screen.findByRole("button", { name: "Save policy" })).toBeInTheDocument();
    expect(invocationsOf("get_container_indexing_policy")).toHaveLength(1);
    expect(screen.queryByRole("radio", { name: "Off" })).not.toBeInTheDocument();
  });

  it("counts the levels of a hierarchical partition key", async () => {
    routeSettings(settings({ partition_key_paths: ["/tenantId", "/userId"] }));
    renderDialog();

    expect(
      await screen.findByText("Hierarchically partitioned container (2 levels)."),
    ).toBeInTheDocument();
  });

  it("shows a dash when the container reports no partition key", async () => {
    routeSettings(settings({ partition_key_paths: [] }));
    renderDialog();

    expect(await screen.findByText("No partition key metadata.")).toBeInTheDocument();
    expect(screen.getByText("—")).toBeInTheDocument();
  });

  it("opens on the stored TTL seconds", async () => {
    routeSettings(settings({ default_ttl: 3600 }));
    renderDialog();

    expect(await screen.findByLabelText("Default expiry (seconds)")).toHaveValue(3600);
    expect(screen.getByRole("radio", { name: "On" })).toHaveAttribute("aria-checked", "true");
  });

  it("reads -1 as on with no default expiry and offers no seconds field", async () => {
    routeSettings(settings({ default_ttl: -1 }));
    renderDialog();

    expect(await screen.findByRole("radio", { name: "On (no default)" })).toHaveAttribute(
      "aria-checked",
      "true",
    );
    expect(screen.queryByLabelText("Default expiry (seconds)")).not.toBeInTheDocument();
  });

  it("keeps Save disabled until something changes", async () => {
    const user = userEvent.setup();
    routeSettings();
    renderDialog();

    const save = await screen.findByRole("button", { name: "Save" });
    expect(save).toBeDisabled();

    await user.click(screen.getByRole("radio", { name: "Geometry" }));
    expect(save).toBeEnabled();
  });

  it("saves a TTL in seconds", async () => {
    const user = userEvent.setup();
    routeSettings();
    const { onComplete } = renderDialog();

    await user.click(await screen.findByRole("radio", { name: "On" }));
    const seconds = screen.getByLabelText("Default expiry (seconds)");
    await user.clear(seconds);
    await user.type(seconds, "86400");
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(invocationsOf("update_container_settings")).toHaveLength(1));
    expect(invocationsOf("update_container_settings")[0]).toEqual({
      request: {
        connection_id: "conn-1",
        database: "orders",
        container: "items",
        default_ttl: 86400,
        geospatial_type: "geography",
      },
    });
    expect(toastSuccess).toHaveBeenCalledWith("Container settings saved");
    expect(onComplete).toHaveBeenCalled();
  });

  it("turns the TTL off by sending null", async () => {
    const user = userEvent.setup();
    routeSettings(settings({ default_ttl: 3600 }));
    renderDialog();

    await user.click(await screen.findByRole("radio", { name: "Off" }));
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(invocationsOf("update_container_settings")).toHaveLength(1));
    expect(
      (invocationsOf("update_container_settings")[0] as { request: { default_ttl: unknown } })
        .request.default_ttl,
    ).toBeNull();
  });

  it("saves the geospatial type", async () => {
    const user = userEvent.setup();
    routeSettings();
    renderDialog();

    await user.click(await screen.findByRole("radio", { name: "Geometry" }));
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() => expect(invocationsOf("update_container_settings")).toHaveLength(1));
    expect(
      (invocationsOf("update_container_settings")[0] as { request: { geospatial_type: unknown } })
        .request.geospatial_type,
    ).toBe("geometry");
  });

  it("blocks a save while the seconds field is invalid", async () => {
    const user = userEvent.setup();
    routeSettings();
    renderDialog();

    await user.click(await screen.findByRole("radio", { name: "On" }));
    const seconds = screen.getByLabelText("Default expiry (seconds)");
    await user.clear(seconds);
    await user.type(seconds, "0");
    await user.click(screen.getByRole("button", { name: "Save" }));

    expect(invocationsOf("update_container_settings")).toHaveLength(0);
    expect(screen.getByRole("alert")).toHaveTextContent("at least 1 second");
    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("at least 1 second"));
  });

  it("keeps the edit when the save fails", async () => {
    const user = userEvent.setup();
    routeSettings();
    renderDialog();

    await user.click(await screen.findByRole("radio", { name: "Geometry" }));
    failCommand("update_container_settings", "etag mismatch");
    await user.click(screen.getByRole("button", { name: "Save" }));

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("etag mismatch")),
    );
    expect(screen.getByRole("radio", { name: "Geometry" })).toHaveAttribute("aria-checked", "true");
    expect(toastSuccess).not.toHaveBeenCalled();
  });

  it("re-reads the container on demand", async () => {
    const user = userEvent.setup();
    routeSettings();
    renderDialog();

    await waitFor(() => expect(invocationsOf("get_container_settings")).toHaveLength(1));
    await user.click(screen.getByRole("button", { name: /reload/i }));

    await waitFor(() => expect(invocationsOf("get_container_settings")).toHaveLength(2));
  });

  it("reports a failed read", async () => {
    routeInvoke({
      get_container_settings: () => {
        throw new Error("read denied");
      },
    });
    renderDialog();

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("read denied")),
    );
  });
});
