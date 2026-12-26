import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { LoadFinding, LoadReport } from "@/lib/types";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { LoadAdvisorPanel } from "./LoadAdvisorPanel";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

function finding(overrides: Partial<LoadFinding> = {}): LoadFinding {
  return {
    code: "index_overhead",
    severity: "warning",
    title: "Index storage is 52.0% of data storage",
    detail: "1.00 GB of index against 2.00 GB of data.",
    recommendation: "Exclude the paths no query uses.",
    evidence: [{ label: "Ratio", value: "52.0%" }],
    action: "indexing_policy",
    ...overrides,
  };
}

function report(overrides: Partial<LoadReport> = {}): LoadReport {
  return {
    timespan: "PT24H",
    interval: "PT1H",
    scope: "orders / items",
    summary: {
      sample_count: 24,
      interval_seconds: 3600,
      total_request_units: 1000,
      peak_ru_per_second: 120,
      avg_ru_per_second: 40,
      total_requests: 900,
      throttled_requests: 0,
      throttle_rate: 0,
      peak_normalized_ru: 42,
      avg_normalized_ru: 20,
      data_bytes: null,
      index_bytes: null,
      throughput: { type: "manual", rus: 400 },
      provisioned_ru: 400,
      operation_mix: [],
      write_share: null,
    },
    findings: [finding()],
    degraded: [],
    ...overrides,
  };
}

function renderPanel(props: Partial<React.ComponentProps<typeof LoadAdvisorPanel>> = {}) {
  render(
    <LoadAdvisorPanel
      connectionId="conn-1"
      database="orders"
      container="items"
      range="PT24H"
      onRangeChange={vi.fn()}
      report={null}
      onReport={vi.fn()}
      {...props}
    />,
  );
}

beforeEach(() => {
  resetInvoke();
  routeInvoke({ analyze_cluster_load: report() });
});

describe("LoadAdvisorPanel", () => {
  it("analyzes the scope with the interval its window uses", async () => {
    renderPanel();

    await waitFor(() => expect(invocationsOf("analyze_cluster_load")).toHaveLength(1));
    expect(invocationsOf("analyze_cluster_load")[0]).toEqual({
      request: {
        connection_id: "conn-1",
        database: "orders",
        container: "items",
        timespan: "PT24H",
        interval: "PT1H",
      },
    });
  });

  it("reads the whole database when no container is given", async () => {
    renderPanel({ container: undefined });

    await waitFor(() => expect(invocationsOf("analyze_cluster_load")).toHaveLength(1));
    expect(
      (invocationsOf("analyze_cluster_load")[0] as { request: { container: string | null } })
        .request.container,
    ).toBeNull();
  });

  it("shows a finding with its evidence and recommendation", () => {
    renderPanel({ report: report() });

    expect(screen.getByText("Index storage is 52.0% of data storage")).toBeInTheDocument();
    expect(screen.getByText("Exclude the paths no query uses.")).toBeInTheDocument();
    expect(screen.getByText("52.0%")).toBeInTheDocument();
    expect(screen.getByText("Warning")).toBeInTheDocument();
  });

  it("offers the action only when the caller can open it", async () => {
    const onAction = vi.fn();
    const { unmount } = render(
      <LoadAdvisorPanel
        connectionId="conn-1"
        database="orders"
        container="items"
        range="PT24H"
        onRangeChange={vi.fn()}
        report={report()}
        onReport={vi.fn()}
        onAction={onAction}
      />,
    );

    // Nothing declared as supported, so the finding is advice with no button.
    expect(screen.queryByRole("button", { name: /open indexing policy/i })).toBeNull();
    unmount();

    renderPanel({
      report: report(),
      onAction,
      supportedActions: ["indexing_policy"],
    });
    await userEvent.click(screen.getByRole("button", { name: /open indexing policy/i }));

    expect(onAction).toHaveBeenCalledWith("indexing_policy");
  });

  it("says a clean window is clean", () => {
    renderPanel({ report: report({ findings: [] }) });

    expect(screen.getByText("Nothing to flag in this window.")).toBeInTheDocument();
  });

  it("lists what it could not measure so gaps do not read as health", () => {
    renderPanel({
      report: report({
        findings: [],
        degraded: ["Request counts could not be read (denied)."],
      }),
    });

    expect(screen.getByText("Not measured")).toBeInTheDocument();
    expect(screen.getByText(/Request counts could not be read/)).toBeInTheDocument();
  });

  it("surfaces a failed analysis inline", async () => {
    routeInvoke({
      analyze_cluster_load: () => {
        throw new Error("monitor read denied");
      },
    });
    renderPanel();

    expect(await screen.findByText(/monitor read denied/)).toBeInTheDocument();
  });

  it("re-analyzes on demand", async () => {
    renderPanel();

    await waitFor(() => expect(invocationsOf("analyze_cluster_load")).toHaveLength(1));
    await userEvent.click(screen.getByRole("button", { name: /re-analyze/i }));

    await waitFor(() => expect(invocationsOf("analyze_cluster_load")).toHaveLength(2));
  });
});
