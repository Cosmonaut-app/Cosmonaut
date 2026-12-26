import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import {
  makeConnection,
  makeResult,
  makeTab,
  resetStores,
  seedConnections,
  seedTabs,
} from "@/test/factories";
import { StatusBar } from "./StatusBar";

describe("StatusBar", () => {
  beforeEach(resetStores);

  it("renders with no connection or tab", () => {
    const { container } = render(<StatusBar />);
    expect(container.firstChild).not.toBeNull();
  });

  it("opens the third-party licenses", async () => {
    vi.stubGlobal(
      "fetch",
      vi.fn(async () => new Response("THIRD-PARTY NOTICES")),
    );
    render(<StatusBar />);

    await userEvent.click(screen.getByRole("button", { name: "Licenses" }));

    expect(await screen.findByText("THIRD-PARTY NOTICES")).toBeInTheDocument();
    vi.unstubAllGlobals();
  });

  it("names the active connection", () => {
    seedConnections([makeConnection()], "conn-1");
    render(<StatusBar />);
    expect(screen.getByText("Primary")).toBeInTheDocument();
  });

  it("shows the active database and container", () => {
    seedConnections([makeConnection()], "conn-1");
    seedTabs([makeTab()]);
    render(<StatusBar />);

    expect(screen.getByText(/orders/)).toBeInTheDocument();
    expect(screen.getByText(/items/)).toBeInTheDocument();
  });

  it("reports result metrics once a query has run", () => {
    seedConnections([makeConnection()], "conn-1");
    seedTabs([makeTab({ result: makeResult({ count: 42, request_charge: 7.25 }) })]);
    render(<StatusBar />);

    expect(screen.getByText(/42/)).toBeInTheDocument();
    expect(screen.getByText(/7\.2/)).toBeInTheDocument();
  });

  it("omits result metrics before any query runs", () => {
    seedConnections([makeConnection()], "conn-1");
    seedTabs([makeTab({ result: null })]);
    render(<StatusBar />);

    expect(screen.queryByText(/RU/)).not.toBeInTheDocument();
  });
});
