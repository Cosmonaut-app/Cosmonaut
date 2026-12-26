import { describe, expect, it } from "vitest";
import { executionModeLabel, planQueryExecution } from "./queryExecution";

const crossPartition = (query: string) => planQueryExecution(query, true);

describe("planQueryExecution — single partition", () => {
  it("lets the backend run anything, aggregates included", () => {
    // Scoped to one logical partition, Cosmos DB executes the whole query, so
    // none of the cross-partition restrictions apply.
    for (const query of [
      "SELECT * FROM c",
      "SELECT VALUE COUNT(1) FROM c",
      "SELECT VALUE AVG(c.total) FROM c",
      "SELECT * FROM c OFFSET 10 LIMIT 5",
    ]) {
      expect(planQueryExecution(query, false).mode).toBe("single-partition");
    }
  });
});

describe("planQueryExecution — gateway", () => {
  it("treats projections and filters as gateway fan-out", () => {
    expect(crossPartition("SELECT * FROM c").mode).toBe("gateway");
    expect(crossPartition("SELECT c.id FROM c WHERE c.status = 'open'").mode).toBe("gateway");
  });

  it("says something sensible for an empty editor", () => {
    expect(crossPartition("   ").mode).toBe("gateway");
  });

  it("fans out a document-level JOIN like any other projection", () => {
    // Joining an array inside each document is per-document work, so the
    // gateway handles it without any merging.
    expect(crossPartition("SELECT * FROM c JOIN t IN c.tags").mode).toBe("gateway");
  });

  it("does not read keywords inside string literals as syntax", () => {
    expect(crossPartition("SELECT * FROM c WHERE c.note = 'group by count( join'").mode).toBe(
      "gateway",
    );
  });
});

describe("planQueryExecution — merged", () => {
  it("marks the shapes that are combined on the client", () => {
    for (const query of [
      "SELECT VALUE COUNT(1) FROM c",
      "SELECT VALUE SUM(c.total) FROM c",
      "SELECT VALUE MIN(c.total) FROM c",
      "SELECT DISTINCT VALUE c.status FROM c",
      "SELECT c.status AS value, COUNT(1) AS count FROM c GROUP BY c.status",
      "SELECT TOP 100 * FROM c ORDER BY c._ts DESC",
    ]) {
      expect(planQueryExecution(query, true).mode, query).toBe("merged");
    }
  });

  it("warns that the cost is paid in every partition", () => {
    expect(crossPartition("SELECT VALUE COUNT(1) FROM c").detail).toMatch(/every partition/i);
  });
});

describe("planQueryExecution — unsupported", () => {
  it("refuses shapes that cannot be merged correctly", () => {
    const cases: [string, RegExp][] = [
      ["SELECT VALUE AVG(c.total) FROM c", /AVG/],
      ["SELECT COUNT(1) AS total FROM c", /SELECT VALUE/],
      ['SELECT VALUE { "min": MIN(c.a), "max": MAX(c.a) } FROM c', /more than one aggregate/],
      ["SELECT DISTINCT c.status FROM c", /DISTINCT/],
      ["SELECT * FROM c ORDER BY c.a, c.b", /more than one field/],
      ["SELECT VALUE COUNT(1) FROM c JOIN t IN c.tags", /JOIN/],
      ["SELECT * FROM c OFFSET 10 LIMIT 5", /OFFSET/],
      ["SELECT c.a AS v, COUNT(1) AS n FROM c GROUP BY c.a ORDER BY c.a", /GROUP BY together/],
      ["SELECT c.a AS v, SUM(c.b) AS n FROM c GROUP BY c.a", /non-count aggregate/],
      ["SELECT c.a, COUNT(1) AS n, MIN(c.b) AS m FROM c GROUP BY c.a", /more than one aggregate/],
    ];

    for (const [query, reason] of cases) {
      const plan = planQueryExecution(query, true);
      expect(plan.mode, query).toBe("unsupported");
      expect(plan.detail, query).toMatch(reason);
    }
  });

  it("handles an aggregate query with no FROM clause", () => {
    // Cosmos DB allows a bare projection; the parser must not run off the end
    // looking for a FROM that is not there.
    const plan = planQueryExecution("SELECT VALUE COUNT(1)", true);
    expect(plan.mode).toBe("merged");
  });

  it("accepts an aggregate that appears only in the filter", () => {
    // The projection has no aggregate to merge, so the row-level filter is the
    // gateway's problem rather than ours.
    expect(planQueryExecution("SELECT VALUE c.total FROM c WHERE c.x = COUNT(1)", true).mode).toBe(
      "merged",
    );
  });

  it("catches a second aggregate in the same projection", () => {
    expect(planQueryExecution("SELECT VALUE COUNT(1) + SUM(c.a) FROM c", true).mode).toBe(
      "unsupported",
    );
  });

  it("points at the way out", () => {
    expect(crossPartition("SELECT VALUE AVG(c.total) FROM c").detail).toMatch(
      /single partition key/i,
    );
  });
});

describe("executionModeLabel", () => {
  it("names every mode", () => {
    expect(executionModeLabel("single-partition")).toBe("single partition");
    expect(executionModeLabel("gateway")).toBe("cross-partition");
    expect(executionModeLabel("merged")).toBe("merged");
    expect(executionModeLabel("unsupported")).toBe("not supported");
  });
});
