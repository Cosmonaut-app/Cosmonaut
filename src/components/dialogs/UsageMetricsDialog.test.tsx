import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { UsageMetricPoint, UsageMetricsResponse } from "@/lib/types";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { metricStats, UsageMetricsDialog } from "./UsageMetricsDialog";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

function point(overrides: Partial<UsageMetricPoint> = {}): UsageMetricPoint {
  return {
    timestamp: "2026-07-22T10:00:00Z",
    metric: "TotalRequestUnits",
    unit: "Count",
    total: 100,
    average: null,
    maximum: null,
    count: null,
    database: "orders",
    container: "items",
    operation: null,
    status_code: "200",
    region: "West Europe",
    ...overrides,
  };
}

function response(points: UsageMetricPoint[] = [point()]): UsageMetricsResponse {
  return {
    resource: {
      id: "/subscriptions/s/resourceGroups/rg/providers/Microsoft.DocumentDB/databaseAccounts/acct",
      account_name: "acct",
      resource_group: "rg",
      subscription_id: "s",
    },
    timespan: "PT24H",
    interval: "PT1H",
    points,
  };
}

function renderDialog(props: Partial<React.ComponentProps<typeof UsageMetricsDialog>> = {}) {
  render(
    <UsageMetricsDialog
      open
      onOpenChange={vi.fn()}
      connectionId="conn-1"
      database="orders"
      {...props}
    />,
  );
}

/** The scrolling region that holds the charts. */
function metricsRegion() {
  return screen.getByRole("region", { name: "Usage metrics" });
}

beforeEach(() => {
  resetInvoke();
  routeInvoke({ get_usage_metrics: response() });
});

describe("metricStats", () => {
  it("has nothing to report for an empty window", () => {
    expect(metricStats([])).toBeNull();
  });

  it("has no spread to report for a single datapoint", () => {
    expect(metricStats([point({ total: 10 })])).toBeNull();
  });

  it("summarises the spread across datapoints", () => {
    const stats = metricStats([point({ total: 10 }), point({ total: 40 }), point({ total: 100 })]);

    expect(stats).toEqual({ min: 10, avg: 50, max: 100 });
  });

  it("falls back through the aggregations Azure Monitor actually returned", () => {
    // Storage metrics come back as averages/maximums, with no total.
    const stats = metricStats([
      point({ total: null, average: 20 }),
      point({ total: null, average: null, maximum: 60 }),
    ]);

    expect(stats).toEqual({ min: 20, avg: 40, max: 60 });
  });
});

describe("UsageMetricsDialog", () => {
  it("does not query Azure Monitor while closed", () => {
    renderDialog({ open: false });

    expect(invocationsOf("get_usage_metrics")).toHaveLength(0);
  });

  it("requests the default 24 hour window for a database", async () => {
    renderDialog();

    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(1));
    expect(invocationsOf("get_usage_metrics")[0]).toEqual({
      request: {
        connection_id: "conn-1",
        database: "orders",
        container: null,
        timespan: "PT24H",
        interval: "PT1H",
        metrics: [
          "TotalRequestUnits",
          "NormalizedRUConsumption",
          "TotalRequests",
          "TotalRequestsPreview",
          "DataUsage",
          "IndexUsage",
        ],
      },
    });
    expect(screen.getByText("orders")).toBeInTheDocument();
  });

  it("scopes the request to a container when given one", async () => {
    renderDialog({ container: "items" });

    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(1));
    expect(
      (invocationsOf("get_usage_metrics")[0] as { request: { container: string } }).request
        .container,
    ).toBe("items");
    expect(screen.getByText("orders / items")).toBeInTheDocument();
  });

  it("keeps the charts in a scrollable, keyboard-reachable region", async () => {
    renderDialog();

    // The charts live in their own overflow container so a short window scrolls
    // the metrics rather than clipping the dialog's footer out of reach.
    const region = metricsRegion();
    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(1));
    expect(region).toHaveAttribute("tabindex", "0");
    expect(region.className).toContain("overflow-y-auto");
    // The label appears on the card and again as the chart's accessible title.
    expect(within(region).getAllByText("RU consumed").length).toBeGreaterThan(0);
  });

  it("shows min, avg and max next to each chart", async () => {
    routeInvoke({
      get_usage_metrics: response([
        point({ total: 10, timestamp: "2026-07-22T10:00:00Z" }),
        point({ total: 90, timestamp: "2026-07-22T11:00:00Z" }),
      ]),
    });
    renderDialog();

    const spread = await screen.findByLabelText("RU consumed spread");
    expect(within(spread).getByText("10")).toBeInTheDocument();
    expect(within(spread).getByText("50")).toBeInTheDocument();
    expect(within(spread).getByText("90")).toBeInTheDocument();
  });

  it("re-requests with the chosen time range", async () => {
    const user = userEvent.setup();
    renderDialog();

    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(1));
    await user.click(screen.getByRole("combobox"));
    await user.click(await screen.findByRole("option", { name: "1 hour" }));

    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(2));
    const second = invocationsOf("get_usage_metrics")[1] as {
      request: { timespan: string; interval: string };
    };
    expect(second.request.timespan).toBe("PT1H");
    expect(second.request.interval).toBe("PT5M");
  });

  it("refreshes on demand", async () => {
    const user = userEvent.setup();
    renderDialog();

    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(1));
    await user.click(screen.getByRole("button", { name: /refresh/i }));

    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(2));
  });

  it("sums request metrics and peaks the gauge metrics", async () => {
    routeInvoke({
      get_usage_metrics: response([
        point({ total: 100 }),
        point({ timestamp: "2026-07-22T11:00:00Z", total: 50 }),
        point({ metric: "NormalizedRUConsumption", total: null, maximum: 42.5 }),
        point({
          metric: "NormalizedRUConsumption",
          timestamp: "2026-07-22T11:00:00Z",
          total: null,
          maximum: 12.5,
        }),
      ]),
    });
    renderDialog();

    // RU is a running total; normalized consumption is a percentage, so its peak
    // is the meaningful summary rather than the sum.
    expect(await screen.findByText("150")).toBeInTheDocument();
    // The peak shows twice for a gauge: as the headline and as the spread's max.
    expect(screen.getAllByText("42.5%")).toHaveLength(2);
    const spread = screen.getByLabelText("Normalized RU spread");
    expect(within(spread).getByText("12.5%")).toBeInTheDocument();
  });

  it("formats stored bytes in binary units", async () => {
    routeInvoke({
      get_usage_metrics: response([
        point({ metric: "DataUsage", total: 2 * 1024 ** 3 }),
        point({ metric: "IndexUsage", total: 5 * 1024 ** 2 }),
        point({ metric: "TotalRequests", total: 900 }),
      ]),
    });
    renderDialog();

    expect(await screen.findByText("2.00 GB")).toBeInTheDocument();
    expect(screen.getByText("5.0 MB")).toBeInTheDocument();
  });

  it("reports small byte counts without rounding to a unit", async () => {
    routeInvoke({
      get_usage_metrics: response([point({ metric: "DataUsage", total: 512 })]),
    });
    renderDialog();

    expect(await screen.findByText("512 B")).toBeInTheDocument();
  });

  it("folds the preview request metric into the main one", async () => {
    routeInvoke({
      get_usage_metrics: response([
        point({ metric: "TotalRequestsPreview", total: 7 }),
        point({ metric: "sqlRequests", timestamp: "2026-07-22T11:00:00Z", total: 3 }),
      ]),
    });
    renderDialog();

    // Azure Monitor names the same counter three ways; the dialog charts one.
    expect(await screen.findByText("10")).toBeInTheDocument();
  });

  it("falls back to a metric's other aggregations when there is no total", async () => {
    // Azure Monitor fills whichever aggregation the metric supports, so each
    // fallback has to hold or a populated chart reads as flat zero.
    routeInvoke({
      get_usage_metrics: response([
        point({ metric: "requestUnits", total: null, average: 4, maximum: null, count: null }),
        point({
          metric: "requestUnits",
          timestamp: "2026-07-22T11:00:00Z",
          total: null,
          average: null,
          maximum: 3,
          count: null,
        }),
        point({
          metric: "requestUnits",
          timestamp: "2026-07-22T12:00:00Z",
          total: null,
          average: null,
          maximum: null,
          count: 2,
        }),
        point({
          metric: "requestUnits",
          timestamp: "2026-07-22T13:00:00Z",
          total: null,
          average: null,
          maximum: null,
          count: null,
        }),
      ]),
    });
    renderDialog();

    expect(await screen.findByText("9")).toBeInTheDocument();
  });

  it("charts an unknown metric under its own name", async () => {
    routeInvoke({
      get_usage_metrics: response([point({ metric: "ServerSideLatency", total: 5 })]),
    });
    renderDialog();

    expect(await screen.findByText("ServerSideLatency: 1")).toBeInTheDocument();
  });

  it("flags 429 throttles", async () => {
    routeInvoke({
      get_usage_metrics: response([point({ metric: "TotalRequests", status_code: "429" })]),
    });
    renderDialog();

    expect(await screen.findByText(/429 throttles found in 1 metric points/)).toBeInTheDocument();
  });

  it("says which metrics could not be read", async () => {
    routeInvoke({
      get_usage_metrics: {
        ...response([]),
        notes: ["TotalRequests: Sampling type is not found. SamplingType:Max."],
      },
    });
    renderDialog();

    // A refused metric and an idle account both draw a flat zero.
    expect(await screen.findByText("Not measured")).toBeInTheDocument();
    expect(screen.getByText(/Sampling type is not found/)).toBeInTheDocument();
  });

  it("draws one card per canonical metric", async () => {
    renderDialog();

    const region = await screen.findByRole("region", { name: "Usage metrics" });
    // Points are grouped by canonical name, so a card keyed on the preview
    // spelling could never match one and sat at zero next to the real Requests
    // card holding the same data.
    expect(within(region).queryByText("TotalRequestsPreview")).toBeNull();
    expect(within(region).getAllByText("Requests").length).toBeGreaterThan(0);
    expect(region.querySelectorAll("svg[role='img']")).toHaveLength(5);
  });

  it("says so when Azure Monitor returned nothing", async () => {
    routeInvoke({ get_usage_metrics: response([]) });
    renderDialog();

    expect(
      await screen.findByText(/Azure Monitor returned no datapoints for this scope/),
    ).toBeInTheDocument();
    expect(within(metricsRegion()).getAllByText("No data").length).toBeGreaterThan(0);
  });

  it("does not analyze load until the advisor tab is opened", async () => {
    const user = userEvent.setup();
    routeInvoke({
      get_usage_metrics: response(),
      analyze_cluster_load: {
        timespan: "PT24H",
        interval: "PT1H",
        scope: "orders",
        summary: {
          sample_count: 1,
          interval_seconds: 3600,
          total_request_units: 100,
          peak_ru_per_second: null,
          avg_ru_per_second: null,
          total_requests: 0,
          throttled_requests: 0,
          throttle_rate: null,
          peak_normalized_ru: null,
          avg_normalized_ru: null,
          data_bytes: null,
          index_bytes: null,
          throughput: null,
          provisioned_ru: null,
          operation_mix: [],
          write_share: null,
        },
        findings: [],
        degraded: [],
      },
    });
    renderDialog();

    // The advisor costs two more Azure Monitor reads, so it waits to be asked.
    await waitFor(() => expect(invocationsOf("get_usage_metrics")).toHaveLength(1));
    expect(invocationsOf("analyze_cluster_load")).toHaveLength(0);

    await user.click(screen.getByRole("tab", { name: "Advisor" }));

    await waitFor(() => expect(invocationsOf("analyze_cluster_load")).toHaveLength(1));
    expect(await screen.findByText("Nothing to flag in this window.")).toBeInTheDocument();
  });

  it("shows the failure inline as well as the empty charts", async () => {
    routeInvoke({
      get_usage_metrics: () => {
        throw new Error("monitor read denied");
      },
    });
    renderDialog();

    expect(await screen.findByText(/monitor read denied/)).toBeInTheDocument();
    expect(screen.getByText("Azure Monitor")).toBeInTheDocument();
  });
});
