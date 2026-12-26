import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { QueryHistoryEntry } from "@/lib/types";
import { useQueryStore } from "@/stores/queryStore";
import { makeTab, resetStores } from "@/test/factories";
import { resetInvoke } from "@/test/invoke";
import { InsightsDashboardPanel } from "./InsightsDashboardPanel";

const toastSuccess = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccess(...args),
    error: vi.fn(),
  },
}));

function historyEntry(overrides: Partial<QueryHistoryEntry> = {}): QueryHistoryEntry {
  return {
    id: crypto.randomUUID(),
    connectionId: "conn-1",
    database: "orders",
    container: "items",
    query: "SELECT * FROM c",
    queryHash: "hash-1",
    executedAt: new Date().toISOString(),
    requestCharge: 10,
    durationMs: 100,
    resultCount: 1,
    roundTrips: 1,
    outputDocumentCount: 1,
    useCrossPartition: false,
    partitionKeyValue: "tenant-a",
    success: true,
    ...overrides,
  };
}

function seed(history: QueryHistoryEntry[]) {
  const tab = makeTab();
  useQueryStore.setState({ tabs: [tab], activeTabId: tab.id, queryHistory: history });
  return tab;
}

describe("InsightsDashboardPanel", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
    toastSuccess.mockClear();
  });

  it("renders nothing without an active tab", () => {
    const { container } = render(<InsightsDashboardPanel />);

    expect(container).toBeEmptyDOMElement();
  });

  it("invites more queries when there is no history", () => {
    seed([]);
    render(<InsightsDashboardPanel />);

    expect(screen.getByText("Not enough query history for this scope yet.")).toBeInTheDocument();
    expect(screen.getByText("Run more queries to build cost rankings.")).toBeInTheDocument();
  });

  it("summarises partition usage and query cost from history", () => {
    seed([
      historyEntry({ partitionKeyValue: "tenant-a", requestCharge: 30 }),
      historyEntry({ partitionKeyValue: "tenant-a", requestCharge: 10 }),
    ]);
    render(<InsightsDashboardPanel />);

    expect(screen.getByText("tenant-a")).toBeInTheDocument();
    // Two runs at 30 and 10 RU aggregate to 40.
    expect(screen.getAllByText("40.00 RU").length).toBeGreaterThan(0);
    // Both the heatmap bucket and the query ranking report the two runs.
    expect(screen.getAllByText("2 runs").length).toBe(2);
  });

  it("reports how many runs survive the current filters", () => {
    seed([historyEntry({ durationMs: 50 }), historyEntry({ durationMs: 900 })]);
    render(<InsightsDashboardPanel />);

    expect(screen.getByText("2 / 2 query runs shown")).toBeInTheDocument();
  });

  it("narrows to slow runs on request", async () => {
    seed([
      historyEntry({ durationMs: 50, partitionKeyValue: "fast" }),
      historyEntry({ durationMs: 900, partitionKeyValue: "slow" }),
    ]);
    render(<InsightsDashboardPanel />);

    await userEvent.click(screen.getByLabelText(/only slow queries/i));

    // 500ms is the slow threshold, so only the 900ms run remains.
    expect(screen.getByText("1 / 2 query runs shown")).toBeInTheDocument();
    expect(screen.getByText("slow")).toBeInTheDocument();
    expect(screen.queryByText("fast")).not.toBeInTheDocument();
  });

  it("narrows to fan-out runs on request", async () => {
    seed([
      historyEntry({ useCrossPartition: false, roundTrips: 1, partitionKeyValue: "single" }),
      historyEntry({ useCrossPartition: true, partitionKeyValue: "fanned" }),
    ]);
    render(<InsightsDashboardPanel />);

    await userEvent.click(screen.getByLabelText(/only fan-out queries/i));

    expect(screen.getByText("1 / 2 query runs shown")).toBeInTheDocument();
  });

  it("treats multiple round trips as fan-out even without the cross-partition flag", async () => {
    seed([
      historyEntry({ useCrossPartition: false, roundTrips: 1 }),
      historyEntry({ useCrossPartition: false, roundTrips: 4 }),
    ]);
    render(<InsightsDashboardPanel />);

    await userEvent.click(screen.getByLabelText(/only fan-out queries/i));

    expect(screen.getByText("1 / 2 query runs shown")).toBeInTheDocument();
  });

  it("surfaces failed runs in the cost ranking", () => {
    seed([historyEntry({ success: true }), historyEntry({ success: false, error: "timeout" })]);
    render(<InsightsDashboardPanel />);

    expect(screen.getByText("1 failed runs")).toBeInTheDocument();
  });

  it("flags a query whose RU cost has drifted up", () => {
    const minutesAgo = (n: number) => new Date(Date.now() - n * 60 * 1000).toISOString();
    seed([
      historyEntry({ requestCharge: 40, executedAt: minutesAgo(1) }),
      historyEntry({ requestCharge: 40, executedAt: minutesAgo(2) }),
      historyEntry({ requestCharge: 10, executedAt: minutesAgo(3) }),
      historyEntry({ requestCharge: 10, executedAt: minutesAgo(4) }),
    ]);
    render(<InsightsDashboardPanel />);

    expect(screen.getByText("1 RU regression")).toBeInTheDocument();
    expect(screen.getByText("+300% RU")).toBeInTheDocument();
  });

  it("keeps the default ranking badge when nothing regressed", () => {
    seed([historyEntry({ requestCharge: 10 }), historyEntry({ requestCharge: 10 })]);
    render(<InsightsDashboardPanel />);

    expect(screen.getByText("Ranked by total RU")).toBeInTheDocument();
    expect(screen.queryByText(/RU regression/)).not.toBeInTheDocument();
  });

  it("disables the CSV exports while there is nothing to export", () => {
    seed([]);
    render(<InsightsDashboardPanel />);

    expect(screen.getByRole("button", { name: /heatmap csv/i })).toBeDisabled();
    expect(screen.getByRole("button", { name: /queries csv/i })).toBeDisabled();
  });

  it("exports the heatmap as a CSV download", async () => {
    // jsdom implements neither object URLs nor navigation, so the download
    // plumbing is stubbed and asserted on rather than performed.
    const createObjectURL = vi.fn(() => "blob:insights");
    const revokeObjectURL = vi.fn();
    vi.stubGlobal("URL", { ...URL, createObjectURL, revokeObjectURL });
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    seed([historyEntry()]);
    render(<InsightsDashboardPanel />);

    await userEvent.click(screen.getByRole("button", { name: /heatmap csv/i }));

    expect(createObjectURL).toHaveBeenCalled();
    expect(clickSpy).toHaveBeenCalled();
    // The object URL is released rather than leaked.
    expect(revokeObjectURL).toHaveBeenCalledWith("blob:insights");
    expect(toastSuccess).toHaveBeenCalledWith(
      expect.stringContaining("insights-heatmap-container-7d.csv"),
    );

    clickSpy.mockRestore();
    vi.unstubAllGlobals();
  });

  it("exports the expensive-query ranking as a CSV download", async () => {
    const createObjectURL = vi.fn(() => "blob:queries");
    vi.stubGlobal("URL", { ...URL, createObjectURL, revokeObjectURL: vi.fn() });
    const clickSpy = vi.spyOn(HTMLAnchorElement.prototype, "click").mockImplementation(() => {});

    seed([historyEntry({ query: 'SELECT * FROM c WHERE c.a = "x,y"' })]);
    render(<InsightsDashboardPanel />);

    await userEvent.click(screen.getByRole("button", { name: /queries csv/i }));

    expect(toastSuccess).toHaveBeenCalledWith(
      expect.stringContaining("insights-expensive-queries-container-7d.csv"),
    );

    clickSpy.mockRestore();
    vi.unstubAllGlobals();
  });

  it("rescopes the history when the scope changes", async () => {
    seed([
      historyEntry({ container: "items" }),
      historyEntry({ container: "other", partitionKeyValue: "elsewhere" }),
    ]);
    render(<InsightsDashboardPanel />);

    // Container scope sees only the active container's runs.
    expect(screen.getByText("1 / 1 query runs shown")).toBeInTheDocument();

    const [scopeSelect] = screen.getAllByRole("combobox");
    await userEvent.click(scopeSelect);
    await userEvent.click(screen.getByRole("option", { name: /current database/i }));

    // Widening to the database picks up the sibling container.
    expect(screen.getByText("2 / 2 query runs shown")).toBeInTheDocument();
  });

  it("excludes runs outside the selected time window", async () => {
    const longAgo = new Date(Date.now() - 40 * 24 * 60 * 60 * 1000).toISOString();
    seed([historyEntry(), historyEntry({ executedAt: longAgo, partitionKeyValue: "old" })]);
    render(<InsightsDashboardPanel />);

    // Default 7d window hides the 40-day-old run.
    expect(screen.getByText("1 / 1 query runs shown")).toBeInTheDocument();

    const [, windowSelect] = screen.getAllByRole("combobox");
    await userEvent.click(windowSelect);
    await userEvent.click(screen.getByRole("option", { name: /all time/i }));

    expect(screen.getByText("2 / 2 query runs shown")).toBeInTheDocument();
  });
});
