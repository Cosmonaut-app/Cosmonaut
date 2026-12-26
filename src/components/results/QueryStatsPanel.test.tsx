import { render, screen } from "@testing-library/react";
import { beforeEach, describe, expect, it } from "vitest";
import { makeResult, makeTab, resetStores, seedTabs } from "@/test/factories";
import { QueryStatsPanel } from "./QueryStatsPanel";

const stats = {
  request_charge: 10,
  retrieved_document_count: 100,
  output_document_count: 50,
  retrieved_document_size: 4096,
  output_document_size: 2048,
  index_hit_document_count: 80,
  index_lookup_time_ms: 1.5,
  document_load_time_ms: 2.5,
  query_engine_execution_time_ms: 3,
  system_function_execution_time_ms: 0.5,
  user_defined_function_execution_time_ms: 0,
  document_write_time_ms: 0,
  round_trips: 2,
  showing_results_from: 1,
  showing_results_to: 50,
  has_more_results: false,
  activity_id: "abc-123",
};

describe("QueryStatsPanel", () => {
  beforeEach(resetStores);

  it("renders nothing before a query has run", () => {
    seedTabs([makeTab({ result: null })]);
    const { container } = render(<QueryStatsPanel />);
    expect(container).toBeEmptyDOMElement();
  });

  it("renders nothing when the result carries no stats", () => {
    seedTabs([makeTab({ result: makeResult({ query_stats: undefined }) })]);
    const { container } = render(<QueryStatsPanel />);
    expect(container).toBeEmptyDOMElement();
  });

  it("shows document counts and sizes", () => {
    seedTabs([
      makeTab({ result: makeResult({ request_charge: 10, query_stats: stats as never }) }),
    ]);
    render(<QueryStatsPanel />);

    expect(screen.getByText("100")).toBeInTheDocument();
    expect(screen.getByText("50")).toBeInTheDocument();
    // Sizes go through the shared formatter.
    expect(screen.getByText("4.0 KB")).toBeInTheDocument();
    expect(screen.getByText("2.0 KB")).toBeInTheDocument();
  });

  it("surfaces the activity id for support correlation", () => {
    seedTabs([makeTab({ result: makeResult({ query_stats: stats as never }) })]);
    render(<QueryStatsPanel />);
    expect(screen.getByText("abc-123")).toBeInTheDocument();
  });

  it("guards derived ratios against a zero output count", () => {
    seedTabs([
      makeTab({
        result: makeResult({
          request_charge: 5,
          query_stats: { ...stats, output_document_count: 0, retrieved_document_count: 0 } as never,
        }),
      }),
    ]);

    // Must not render NaN or Infinity from dividing by zero.
    render(<QueryStatsPanel />);
    expect(document.body.textContent).not.toMatch(/NaN|Infinity/);
  });
});
