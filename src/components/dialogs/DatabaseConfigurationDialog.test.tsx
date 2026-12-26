import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { ContainerConfigurationReview, DatabaseConfigurationReview } from "@/lib/types";
import { resetStores } from "@/test/factories";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { DatabaseConfigurationDialog } from "./DatabaseConfigurationDialog";

const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: { success: vi.fn(), error: (...args: unknown[]) => toastError(...args) },
}));

function container(
  overrides: Partial<ContainerConfigurationReview> = {},
): ContainerConfigurationReview {
  return {
    id: "items",
    partition_key_paths: ["/tenantId"],
    throughput: null,
    throughput_source: "shared_database",
    default_ttl: null,
    unique_key_count: 0,
    indexing_mode: "consistent",
    automatic_indexing: true,
    included_path_count: 1,
    excluded_path_count: 0,
    client_encryption_policy: null,
    ...overrides,
  } as ContainerConfigurationReview;
}

function review(overrides: Partial<DatabaseConfigurationReview> = {}): DatabaseConfigurationReview {
  return {
    database: "orders",
    throughput: { type: "manual", rus: 400 },
    container_count: 1,
    shared_throughput_container_count: 1,
    dedicated_throughput_container_count: 0,
    containers: [container()],
    ...overrides,
  } as DatabaseConfigurationReview;
}

function renderDialog(open = true) {
  return render(
    <DatabaseConfigurationDialog
      open={open}
      onOpenChange={vi.fn()}
      connectionId="conn-1"
      database="orders"
    />,
  );
}

describe("DatabaseConfigurationDialog", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
    toastError.mockClear();
  });

  it("does not query the backend while closed", () => {
    routeInvoke({ review_database_configuration: review() });
    renderDialog(false);

    expect(invocationsOf("review_database_configuration")).toHaveLength(0);
  });

  it("reviews the database when opened", async () => {
    routeInvoke({ review_database_configuration: review() });
    renderDialog();

    await waitFor(() => expect(invocationsOf("review_database_configuration")).toHaveLength(1));
    expect(screen.getByText("orders")).toBeInTheDocument();
  });

  it("shows manual database throughput", async () => {
    routeInvoke({
      review_database_configuration: review({ throughput: { type: "manual", rus: 4000 } }),
    });
    renderDialog();

    expect(await screen.findByText("Manual 4,000 RU/s")).toBeInTheDocument();
  });

  it("shows autoscale database throughput", async () => {
    routeInvoke({
      review_database_configuration: review({
        throughput: { type: "autoscale", max_rus: 10000 },
      }),
    });
    renderDialog();

    expect(await screen.findByText("Autoscale 10,000 RU/s")).toBeInTheDocument();
  });

  it("spells out the autoscale range and its cost, as the create dialog does", async () => {
    routeInvoke({
      review_database_configuration: review({
        throughput: { type: "autoscale", max_rus: 4000 },
      }),
    });
    renderDialog();

    expect(await screen.findByText("400 - 4,000 RU/s")).toBeInTheDocument();
    expect(screen.getByText(/scales up to the maximum, from a minimum of 10%/)).toBeInTheDocument();
    expect(
      screen.getByText(/Estimated monthly cost \(USD\): \$35\.04 - \$350\.40/),
    ).toBeInTheDocument();
  });

  it("prices a manual database offer per hour, day and month", async () => {
    routeInvoke({
      review_database_configuration: review({ throughput: { type: "manual", rus: 400 } }),
    });
    renderDialog();

    expect(await screen.findByText("400 RU/s")).toBeInTheDocument();
    expect(
      screen.getByText(/shared by every container in it, at a fixed rate/),
    ).toBeInTheDocument();
    expect(
      screen.getByText(/\$0\.032 hourly \/ \$0\.77 daily \/ \$23\.36 monthly/),
    ).toBeInTheDocument();
  });

  it("explains an unprovisioned database instead of quoting a cost", async () => {
    routeInvoke({
      review_database_configuration: review({
        throughput: null,
        shared_throughput_container_count: 0,
        dedicated_throughput_container_count: 1,
        containers: [container({ throughput_source: "dedicated" })],
      }),
    });
    renderDialog();

    expect(
      await screen.findByText(/No throughput is provisioned on this database/),
    ).toBeInTheDocument();
    expect(screen.queryByText(/Estimated/)).not.toBeInTheDocument();
  });

  it("reads the mode off the database offer even with no shared containers yet", async () => {
    routeInvoke({
      review_database_configuration: review({
        throughput: { type: "manual", rus: 400 },
        container_count: 0,
        shared_throughput_container_count: 0,
        containers: [],
      }),
    });
    renderDialog();

    expect(await screen.findByText("Shared database throughput")).toBeInTheDocument();
  });

  it("reports a database with no dedicated offer", async () => {
    routeInvoke({
      review_database_configuration: review({
        throughput: null,
        shared_throughput_container_count: 0,
        dedicated_throughput_container_count: 1,
        containers: [container({ throughput_source: "dedicated" })],
      }),
    });
    renderDialog();

    // Both the database tile and the container row report the absent offer.
    expect(await screen.findAllByText("No dedicated offer")).toHaveLength(2);
    // With no shared containers the mode flips to per-container throughput.
    expect(screen.getByText("Container throughput")).toBeInTheDocument();
  });

  it("labels shared database throughput", async () => {
    routeInvoke({ review_database_configuration: review() });
    renderDialog();

    expect(await screen.findByText("Shared database throughput")).toBeInTheDocument();
    expect(screen.getByText("Shared database")).toBeInTheDocument();
    expect(screen.getByText("Uses database throughput")).toBeInTheDocument();
  });

  it("describes a dedicated container offer", async () => {
    routeInvoke({
      review_database_configuration: review({
        containers: [
          container({
            throughput_source: "dedicated",
            throughput: { type: "manual", rus: 800 },
          }),
        ],
      }),
    });
    renderDialog();

    expect(await screen.findByText("Dedicated")).toBeInTheDocument();
    expect(screen.getByText("Manual 800 RU/s")).toBeInTheDocument();
  });

  it("describes a container with no offer at all", async () => {
    routeInvoke({
      review_database_configuration: review({
        containers: [container({ throughput_source: "none" })],
      }),
    });
    renderDialog();

    expect(await screen.findByText("No offer")).toBeInTheDocument();
  });

  it.each([
    [null, "TTL: Off"],
    [-1, "TTL: On, no default expiry"],
    [3600, "TTL: 3,600s"],
  ])("renders TTL %s as %s", async (ttl, expected) => {
    routeInvoke({
      review_database_configuration: review({
        containers: [container({ default_ttl: ttl as number | null })],
      }),
    });
    renderDialog();

    expect(await screen.findByText(expected)).toBeInTheDocument();
  });

  it("flags containers carrying an encryption policy", async () => {
    routeInvoke({
      review_database_configuration: review({
        containers: [
          container({
            client_encryption_policy: {
              included_paths: [
                {
                  path: "/ssn",
                  client_encryption_key_id: "cek1",
                  encryption_type: "Deterministic",
                  encryption_algorithm: "AEAD_AES_256_CBC_HMAC_SHA256",
                },
              ],
              policy_format_version: 2,
            },
          }),
        ],
      }),
    });
    renderDialog();

    expect(await screen.findByText("AE")).toBeInTheDocument();
  });

  it("notes when a container reports no partition key metadata", async () => {
    routeInvoke({
      review_database_configuration: review({
        containers: [container({ partition_key_paths: [] })],
      }),
    });
    renderDialog();

    expect(await screen.findByText("No partition key metadata")).toBeInTheDocument();
  });

  it("falls back to a default label when the indexing mode is missing", async () => {
    routeInvoke({
      review_database_configuration: review({
        containers: [container({ indexing_mode: null })],
      }),
    });
    renderDialog();

    expect(await screen.findByText(/Index: default/)).toBeInTheDocument();
  });

  it("marks manual indexing explicitly", async () => {
    routeInvoke({
      review_database_configuration: review({
        containers: [container({ automatic_indexing: false })],
      }),
    });
    renderDialog();

    expect(await screen.findByText(/consistent manual/)).toBeInTheDocument();
  });

  it("reports an empty database", async () => {
    routeInvoke({
      review_database_configuration: review({ container_count: 0, containers: [] }),
    });
    renderDialog();

    expect(await screen.findByText("No containers found.")).toBeInTheDocument();
  });

  it("re-reviews on demand", async () => {
    routeInvoke({ review_database_configuration: review() });
    renderDialog();

    await waitFor(() => expect(invocationsOf("review_database_configuration")).toHaveLength(1));

    await userEvent.click(screen.getByRole("button", { name: /refresh/i }));

    await waitFor(() => expect(invocationsOf("review_database_configuration")).toHaveLength(2));
  });

  it("reports a failed review", async () => {
    routeInvoke({
      review_database_configuration: () => {
        throw new Error("offer read denied");
      },
    });
    renderDialog();

    await waitFor(() =>
      expect(toastError).toHaveBeenCalledWith(expect.stringContaining("offer read denied")),
    );
  });
});
