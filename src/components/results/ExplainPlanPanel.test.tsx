import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { useQueryStore } from "@/stores/queryStore";
import { makeResult, makeTab, resetStores } from "@/test/factories";
import { resetInvoke } from "@/test/invoke";
import { ExplainPlanPanel } from "./ExplainPlanPanel";

/** Seeds an active tab carrying a query and a result to analyse. */
function seedQuery(query: string, overrides = {}, resultOverrides = {}) {
  const tab = makeTab({
    query,
    result: makeResult({
      documents: [{ id: "a" }],
      count: 1,
      request_charge: 42,
      ...resultOverrides,
    }),
    ...overrides,
  });
  useQueryStore.setState({ tabs: [tab], activeTabId: tab.id });
  return tab;
}

describe("ExplainPlanPanel", () => {
  beforeEach(() => {
    resetInvoke();
    resetStores();
  });

  it("renders nothing without a result to explain", () => {
    const tab = makeTab({ result: null });
    useQueryStore.setState({ tabs: [tab], activeTabId: tab.id });

    const { container } = render(<ExplainPlanPanel />);

    expect(container).toBeEmptyDOMElement();
  });

  it("reports the runtime metrics of the execution", () => {
    seedQuery(
      "SELECT c.id FROM c WHERE c.tenantId = 'x'",
      {},
      {
        request_charge: 12.345,
        duration_ms: 250,
        ru_per_sec: 49.38,
      },
    );
    render(<ExplainPlanPanel />);

    expect(screen.getByText("12.35 RU")).toBeInTheDocument();
    expect(screen.getByText("250ms")).toBeInTheDocument();
    expect(screen.getByText("49.38 RU/s")).toBeInTheDocument();
  });

  it("describes a partition-scoped filtered query as a focused path", () => {
    seedQuery("SELECT c.id FROM c WHERE c.tenantId = 'x'", {
      useCrossPartition: false,
      partitionKeyPaths: ["/tenantId"],
      selectedPartitionKeyPath: "/tenantId",
    });
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Single Partition")).toBeInTheDocument();
    expect(screen.getByText("Filter")).toBeInTheDocument();
    // The partition key field appears in the predicate, so alignment is likely.
    expect(
      screen.getByText("Filter likely uses partition-aligned predicates."),
    ).toBeInTheDocument();
  });

  it("flags a cross-partition query as a fan-out with a high-severity note", () => {
    seedQuery("SELECT c.id FROM c WHERE c.name = 'x'", { useCrossPartition: true });
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Partition Fan-out")).toBeInTheDocument();
    expect(screen.getByText("Cross-partition fan-out")).toBeInTheDocument();
    expect(screen.getAllByText("high").length).toBeGreaterThan(0);
  });

  it("flags a missing WHERE clause as a scan", () => {
    seedQuery("SELECT c.id FROM c");
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Scan")).toBeInTheDocument();
    expect(screen.getByText("Missing selective filter")).toBeInTheDocument();
  });

  it("flags SELECT * as a wide projection", () => {
    seedQuery("SELECT * FROM c WHERE c.tenantId = 'x'");
    render(<ExplainPlanPanel />);

    expect(screen.getByText("SELECT * returns full documents.")).toBeInTheDocument();
    expect(screen.getByText("Wide projection")).toBeInTheDocument();
  });

  it("adds a sort step for ORDER BY", () => {
    seedQuery("SELECT c.id FROM c WHERE c.tenantId = 'x' ORDER BY c.createdAt");
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Sort")).toBeInTheDocument();
  });

  it("warns that an unaligned sort may be expensive", () => {
    // No partition key field in the query, so the sort cannot be partition-aligned.
    seedQuery("SELECT c.id FROM c WHERE c.name = 'x' ORDER BY c.createdAt");
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Sort may be expensive")).toBeInTheDocument();
  });

  it("adds an aggregate step for aggregate functions", () => {
    seedQuery("SELECT COUNT(1) FROM c WHERE c.tenantId = 'x'");
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Aggregate")).toBeInTheDocument();
  });

  it.each([
    ["JOIN", "SELECT c.id FROM c JOIN t IN c.tags WHERE c.tenantId = 'x'"],
    ["LIKE", "SELECT c.id FROM c WHERE c.tenantId LIKE 'x%'"],
    ["OFFSET", "SELECT c.id FROM c WHERE c.tenantId = 'x' OFFSET 10 LIMIT 5"],
  ])("flags %s as a potentially expensive operator", (_label, query) => {
    seedQuery(query);
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Potentially expensive operators")).toBeInTheDocument();
  });

  it("calls out a cheap execution as a healthy baseline", () => {
    seedQuery("SELECT c.id FROM c WHERE c.tenantId = 'x'", {}, { request_charge: 2.5 });
    render(<ExplainPlanPanel />);

    expect(screen.getByText("Healthy RU profile")).toBeInTheDocument();
    expect(screen.getByText("low")).toBeInTheDocument();
  });

  it("does not call an expensive execution healthy", () => {
    seedQuery("SELECT c.id FROM c WHERE c.tenantId = 'x'", {}, { request_charge: 5.01 });
    render(<ExplainPlanPanel />);

    expect(screen.queryByText("Healthy RU profile")).not.toBeInTheDocument();
  });

  it("treats a partition key path with regex characters literally", () => {
    // An unescaped path would make the alignment probe throw or mis-match.
    seedQuery("SELECT c.id FROM c WHERE c.a_b = 'x'", {
      partitionKeyPaths: ["/a.b+c"],
      selectedPartitionKeyPath: "/a.b+c",
    });

    expect(() => render(<ExplainPlanPanel />)).not.toThrow();
    expect(screen.getByText("Filter")).toBeInTheDocument();
  });
});
