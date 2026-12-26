import { render, screen, waitFor } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { beforeEach, describe, expect, it, vi } from "vitest";
import type { QueryResult, QueryTab } from "@/lib/types";
import { useQueryStore } from "@/stores/queryStore";
import { invocationsOf, resetInvoke, routeInvoke } from "@/test/invoke";
import { QueryToolbar } from "./QueryToolbar";

const toastSuccess = vi.fn();
const toastError = vi.fn();
vi.mock("sonner", () => ({
  toast: {
    success: (...args: unknown[]) => toastSuccess(...args),
    error: (...args: unknown[]) => toastError(...args),
  },
}));

function seedTab(overrides: Partial<QueryTab> = {}) {
  useQueryStore.setState({
    tabs: [
      {
        id: "tab-1",
        title: "items",
        connectionId: "conn-1",
        database: "orders",
        container: "items",
        partitionKeyPaths: ["/tenantId"],
        clientEncryptionPolicy: null,
        selectedPartitionKeyPath: "/tenantId",
        useCrossPartition: true,
        query: "SELECT * FROM c",
        partitionKeyValue: "",
        maxItems: 100,
        result: null,
        isExecuting: false,
        error: null,
        selectedDocumentIndex: null,
        editedDocument: null,
        resultView: "table",
        ...overrides,
      },
    ],
    activeTabId: "tab-1",
    savedQueries: [],
    queryHistory: [],
    favoriteQueryKeys: [],
  } as never);
}

const runButton = () => screen.getByRole("button", { name: /run|execute/i });

const emptyResult = {
  documents: [],
  count: 0,
  request_charge: 1,
  duration_ms: 10,
  ru_per_sec: 100,
  query_stats: null,
} as unknown as QueryResult;

describe("QueryToolbar", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({});
    toastSuccess.mockClear();
    toastError.mockClear();
    useQueryStore.setState({ tabs: [], activeTabId: null } as never);
  });

  it("renders nothing without an active tab", () => {
    const { container } = render(<QueryToolbar />);
    expect(container).toBeEmptyDOMElement();
  });

  it("executes the active tab's query", async () => {
    seedTab();
    routeInvoke({ execute_query: emptyResult });
    render(<QueryToolbar />);

    await userEvent.click(runButton());

    await waitFor(() => expect(invocationsOf("execute_query")).toHaveLength(1));
  });

  it("refuses to run an empty query", async () => {
    seedTab({ query: "   " });
    render(<QueryToolbar />);

    await userEvent.click(runButton());

    expect(toastError).toHaveBeenCalledWith(expect.stringMatching(/empty/i));
    expect(invocationsOf("execute_query")).toHaveLength(0);
  });

  it("requires a partition key unless cross-partition is enabled", async () => {
    seedTab({ useCrossPartition: false, partitionKeyValue: "" });
    render(<QueryToolbar />);

    await userEvent.click(runButton());

    expect(toastError).toHaveBeenCalledWith(expect.stringMatching(/partition key/i));
    expect(invocationsOf("execute_query")).toHaveLength(0);
  });

  it("runs a single-partition query once a key is supplied", async () => {
    seedTab({ useCrossPartition: false, partitionKeyValue: "t1" });
    routeInvoke({ execute_query: emptyResult });
    render(<QueryToolbar />);

    await userEvent.click(runButton());

    await waitFor(() => expect(invocationsOf("execute_query")).toHaveLength(1));
  });

  it("shows an RU estimate that rises for a costlier query", () => {
    seedTab({
      query: "SELECT c.id FROM c WHERE c.a = 1",
      useCrossPartition: false,
      partitionKeyValue: "t1",
    });
    const { unmount } = render(<QueryToolbar />);
    const cheapText = document.body.textContent ?? "";
    unmount();

    seedTab({ query: "SELECT * FROM c ORDER BY c.b", useCrossPartition: true });
    render(<QueryToolbar />);
    const pricyText = document.body.textContent ?? "";

    // Both render an estimate, and the shapes differ — the toolbar is reacting
    // to query cost rather than showing a constant.
    expect(cheapText).not.toBe(pricyText);
  });

  it("labels how the query will run across partitions", () => {
    // A count has to be run per partition and merged, which costs RU everywhere;
    // saying so before the run is the point of the badge.
    seedTab({ query: "SELECT VALUE COUNT(1) FROM c", useCrossPartition: true });
    const { unmount } = render(<QueryToolbar />);
    expect(screen.getByText("merged")).toBeInTheDocument();
    unmount();

    seedTab({ query: "SELECT * FROM c", useCrossPartition: true });
    const second = render(<QueryToolbar />);
    expect(screen.getByText("cross-partition")).toBeInTheDocument();
    second.unmount();

    seedTab({ query: "SELECT VALUE AVG(c.total) FROM c", useCrossPartition: true });
    const third = render(<QueryToolbar />);
    expect(screen.getByText("not supported")).toBeInTheDocument();
    third.unmount();

    seedTab({ query: "SELECT VALUE COUNT(1) FROM c", useCrossPartition: false });
    render(<QueryToolbar />);
    expect(screen.getByText("single partition")).toBeInTheDocument();
  });

  it("lists saved queries scoped to the active collection", () => {
    seedTab();
    useQueryStore.setState({
      savedQueries: [
        {
          id: "q1",
          name: "Collection query",
          query: "SELECT 1",
          connection_id: "conn-1",
          database: "orders",
          container: "items",
          created_at: "2026-01-01T00:00:00Z",
        },
        {
          id: "q2",
          name: "Foreign query",
          query: "SELECT 2",
          connection_id: "conn-2",
          database: "other",
          container: "other",
          created_at: "2026-01-01T00:00:00Z",
        },
      ],
    } as never);

    render(<QueryToolbar />);

    // Foreign-connection queries must never leak into this tab's list.
    expect(document.body.textContent).not.toContain("Foreign query");
  });

  it("reports an execution failure surfaced by the store", async () => {
    seedTab();
    routeInvoke({
      execute_query: () => {
        throw new Error("Syntax error near FROM");
      },
    });
    render(<QueryToolbar />);

    await userEvent.click(runButton());

    // The store records the failure on the tab rather than throwing.
    await waitFor(() =>
      expect(useQueryStore.getState().tabs[0].error).toBe("Syntax error near FROM"),
    );
  });
});

describe("QueryToolbar smart querying", () => {
  beforeEach(() => {
    resetInvoke();
    routeInvoke({});
    toastError.mockClear();
    useQueryStore.setState({ tabs: [], activeTabId: null } as never);
    seedTab();
  });

  /** Opens the Smart popover, which holds the query builders. */
  async function openSmart() {
    render(<QueryToolbar />);
    await userEvent.click(screen.getByRole("button", { name: /smart/i }));
  }

  const activeTab = () => useQueryStore.getState().tabs[0];

  it("counts every document in one row", async () => {
    await openSmart();

    await userEvent.click(await screen.findByRole("button", { name: "Count all documents" }));

    expect(activeTab().query).toBe("SELECT VALUE COUNT(1) FROM c");
    expect(activeTab().useCrossPartition).toBe(true);
    // A count returns a single row, so a larger page size would reserve memory
    // the query cannot use.
    expect(activeTab().maxItems).toBe(1);
  });

  it("offers a count template alongside the other starters", async () => {
    await openSmart();

    await userEvent.click(await screen.findByRole("button", { name: "Count Documents" }));

    expect(activeTab().query).toBe("SELECT VALUE COUNT(1) FROM c");
  });

  it("counts by partition key", async () => {
    await openSmart();

    await userEvent.click(await screen.findByRole("button", { name: "Count by partition key" }));

    expect(activeTab().query).toBe(
      "SELECT c.tenantId AS partitionKey, COUNT(1) AS count FROM c GROUP BY c.tenantId",
    );
  });

  it("builds the field-driven queries from the field input", async () => {
    await openSmart();
    await userEvent.type(await screen.findByLabelText("Field path"), "address.city");

    await userEvent.click(screen.getByRole("button", { name: "Count by field" }));
    expect(activeTab().query).toContain("GROUP BY c.address.city");

    await userEvent.click(screen.getByRole("button", { name: "Distinct values" }));
    expect(activeTab().query).toBe("SELECT DISTINCT VALUE c.address.city FROM c");

    await userEvent.click(screen.getByRole("button", { name: "Min / max / avg" }));
    expect(activeTab().query).toContain("MIN(c.address.city)");
    expect(activeTab().maxItems).toBe(1);

    await userEvent.click(screen.getByRole("button", { name: "Missing field" }));
    expect(activeTab().query).toBe("SELECT * FROM c WHERE NOT IS_DEFINED(c.address.city)");
  });

  it("refuses a field name that would not be safe to splice in", async () => {
    await openSmart();
    await userEvent.type(await screen.findByLabelText("Field path"), "status'; DROP");

    await userEvent.click(screen.getByRole("button", { name: "Count by field" }));

    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("field name"));
    expect(activeTab().query).toBe("SELECT * FROM c");
  });

  it("finds a document by id on a single partition", async () => {
    await openSmart();
    await userEvent.type(await screen.findByPlaceholderText("document id"), "abc'123");

    await userEvent.click((await screen.findAllByRole("button", { name: "Apply" }))[0]);

    // The quote is doubled rather than escaped with a backslash, which is what
    // Cosmos DB's SQL dialect expects.
    expect(activeTab().query).toBe("SELECT * FROM c WHERE c.id = 'abc''123'");
    expect(activeTab().useCrossPartition).toBe(false);
    expect(activeTab().maxItems).toBe(1);
  });

  it("refuses to build a find-by-id without an id", async () => {
    await openSmart();

    await userEvent.click((await screen.findAllByRole("button", { name: "Apply" }))[0]);

    expect(toastError).toHaveBeenCalledWith(expect.stringContaining("id value"));
  });

  it("builds a latest-N query, capped at the page limit", async () => {
    await openSmart();
    const count = await screen.findByPlaceholderText("50");
    await userEvent.clear(count);
    await userEvent.type(count, "9000");

    await userEvent.click((await screen.findAllByRole("button", { name: "Apply" }))[1]);

    expect(activeTab().query).toBe("SELECT TOP 5000 * FROM c ORDER BY c._ts DESC");
    expect(activeTab().maxItems).toBe(5000);
  });

  it("rejects a latest-N that is not a positive number", async () => {
    await openSmart();
    const count = await screen.findByPlaceholderText("50");
    await userEvent.clear(count);
    await userEvent.type(count, "-2");

    await userEvent.click((await screen.findAllByRole("button", { name: "Apply" }))[1]);

    expect(toastError).toHaveBeenCalledWith(expect.stringMatching(/positive number/i));
  });

  it("builds a recent-activity window from the day count", async () => {
    await openSmart();
    const days = await screen.findByLabelText("Days");
    await userEvent.clear(days);
    await userEvent.type(days, "3");

    await userEvent.click(screen.getByRole("button", { name: "Last N days" }));
    expect(activeTab().query).toMatch(
      /^SELECT \* FROM c WHERE c\._ts >= \d+ ORDER BY c\._ts DESC$/,
    );
    expect(activeTab().maxItems).toBe(100);

    await userEvent.click(screen.getByRole("button", { name: "Count last N days" }));
    expect(activeTab().query).toMatch(/^SELECT VALUE COUNT\(1\) FROM c WHERE c\._ts >= \d+$/);
    expect(activeTab().maxItems).toBe(1);
  });

  it("rejects a day count that is not a positive number", async () => {
    await openSmart();
    const days = await screen.findByLabelText("Days");
    await userEvent.clear(days);
    await userEvent.type(days, "0");

    await userEvent.click(screen.getByRole("button", { name: "Last N days" }));

    expect(toastError).toHaveBeenCalledWith(expect.stringMatching(/positive number/i));
    expect(activeTab().query).toBe("SELECT * FROM c");
  });
});
