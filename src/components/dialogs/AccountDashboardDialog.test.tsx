import { render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { AccountDashboard, DashboardPanel } from "@/lib/types";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { AccountDashboardDialog } from "./AccountDashboardDialog";

vi.mock("sonner", () => ({ toast: { success: vi.fn(), error: vi.fn() } }));

function panel(overrides: Partial<DashboardPanel> = {}): DashboardPanel {
  return {
    id: "requests",
    title: "Total Requests",
    subtitle: "By status code.",
    unit: "count",
    aggregation: "total",
    interval: "PT1H",
    series: [
      {
        label: "200",
        points: [
          { timestamp: "2026-07-30T10:00:00Z", value: 7000 },
          { timestamp: "2026-07-30T11:00:00Z", value: 808 },
        ],
        headline: 7808,
        peak: 7000,
        total: 7808,
      },
      {
        label: "429",
        points: [{ timestamp: "2026-07-30T10:00:00Z", value: 39 }],
        headline: 39,
        peak: 39,
        total: 39,
      },
    ],
    series_truncated: 0,
    ...overrides,
  };
}

function dashboard(overrides: Partial<AccountDashboard> = {}): AccountDashboard {
  return {
    account_name: "cosmos-contoso-stg",
    timespan: "PT24H",
    interval: "PT1H",
    panels: [panel()],
    degraded: [],
    ...overrides,
  };
}

function renderDialog(props: Partial<React.ComponentProps<typeof AccountDashboardDialog>> = {}) {
  render(
    <AccountDashboardDialog
      open
      onOpenChange={vi.fn()}
      connectionId="conn-1"
      connectionName="staging"
      {...props}
    />,
  );
}

beforeEach(() => {
  resetInvoke();
  routeInvoke({ get_account_dashboard: dashboard() });
});

describe("AccountDashboardDialog", () => {
  it("does not read Azure Monitor while closed", () => {
    renderDialog({ open: false });

    expect(invocationsOf("get_account_dashboard")).toHaveLength(0);
  });

  it("requests the default 24 hour window with its bucket", async () => {
    renderDialog();

    await waitFor(() => expect(invocationsOf("get_account_dashboard")).toHaveLength(1));
    expect(invocationsOf("get_account_dashboard")[0]).toEqual({
      request: { connection_id: "conn-1", timespan: "PT24H", interval: "PT1H" },
    });
  });

  it("plots one line per series and names each in the legend", async () => {
    renderDialog();

    const region = await screen.findByRole("region", { name: "Account metrics" });
    // By role: the title also appears as the chart's accessible name.
    expect(within(region).getByRole("heading", { name: "Total Requests" })).toBeInTheDocument();
    expect(within(region).getByText("200")).toBeInTheDocument();
    expect(within(region).getByText("7,808")).toBeInTheDocument();
    expect(within(region).getByText("39")).toBeInTheDocument();
    expect(region.querySelectorAll("polyline")).toHaveLength(2);
  });

  it("shows the account name Azure reported rather than the connection's", async () => {
    renderDialog();

    expect(await screen.findByText("cosmos-contoso-stg")).toBeInTheDocument();
  });

  it("re-reads with the chosen window", async () => {
    const user = userEvent.setup();
    renderDialog();

    await waitFor(() => expect(invocationsOf("get_account_dashboard")).toHaveLength(1));
    await user.click(screen.getByRole("combobox"));
    await user.click(await screen.findByRole("option", { name: "1 hour" }));

    await waitFor(() => expect(invocationsOf("get_account_dashboard")).toHaveLength(2));
    const second = invocationsOf("get_account_dashboard")[1] as {
      request: { timespan: string; interval: string };
    };
    expect(second.request).toEqual({
      connection_id: "conn-1",
      timespan: "PT1H",
      interval: "PT5M",
    });
  });

  it("names the panels it could not read", async () => {
    routeInvoke({
      get_account_dashboard: dashboard({
        panels: [],
        degraded: ["Service Availability could not be read (metric not found)."],
      }),
    });
    renderDialog();

    // A panel that is simply absent would read as "nothing to report".
    expect(await screen.findByText("Not available for this account")).toBeInTheDocument();
    expect(screen.getByText(/Service Availability could not be read/)).toBeInTheDocument();
  });

  it("says when a panel had no datapoints", async () => {
    routeInvoke({
      get_account_dashboard: dashboard({ panels: [panel({ series: [] })] }),
    });
    renderDialog();

    expect(await screen.findByText("No datapoints in this window.")).toBeInTheDocument();
  });

  it("reports the series it left out", async () => {
    routeInvoke({
      get_account_dashboard: dashboard({ panels: [panel({ series_truncated: 3 })] }),
    });
    renderDialog();

    expect(await screen.findByText("3 more not shown.")).toBeInTheDocument();
  });

  it("shows the coarser bucket a panel fell back to", async () => {
    routeInvoke({
      get_account_dashboard: dashboard({
        panels: [panel({ id: "availability", title: "Service Availability", interval: "PT1H" })],
      }),
    });
    renderDialog();

    expect(await screen.findByText("PT1H")).toBeInTheDocument();
  });

  it("surfaces a failed read inline", async () => {
    routeInvoke({
      get_account_dashboard: () => {
        throw new Error("monitor read denied");
      },
    });
    renderDialog();

    expect(await screen.findByText(/monitor read denied/)).toBeInTheDocument();
  });
});
