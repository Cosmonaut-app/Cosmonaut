/**
 * How a query will be executed, so the toolbar can say so before it is run.
 *
 * Cosmos DB executes a query against one physical partition at a time. Shapes
 * that must see the whole container — aggregates, GROUP BY, DISTINCT, ORDER BY —
 * are run per partition and merged by the client. A few shapes cannot be merged
 * correctly at all and are refused rather than answered wrongly.
 *
 * These rules mirror `src-tauri/src/query_shape.rs`, which is the authority; this
 * copy exists only to label the query in the editor without a round trip. A
 * disagreement shows up as a label that does not match the error, never as a
 * wrong result.
 */

export type QueryExecutionMode =
  /** Scoped to one logical partition — the backend runs it whole. */
  | "single-partition"
  /** Simple projection or filter — Cosmos DB fans it out itself. */
  | "gateway"
  /** Run once per physical partition and combined here. */
  | "merged"
  /** Cannot be answered correctly across partitions. */
  | "unsupported";

export interface QueryExecutionPlan {
  mode: QueryExecutionMode;
  /** One line explaining the mode, for a tooltip. */
  detail: string;
}

/** Removes string literals so keywords inside them are not read as syntax. */
function withoutStringLiterals(query: string): string {
  let result = "";
  let inString = false;
  for (const char of query) {
    if (char === "'") {
      inString = !inString;
      continue;
    }
    result += inString ? " " : char;
  }
  return result;
}

function normalize(query: string): string {
  return withoutStringLiterals(query).replace(/\s+/g, " ").trim().toUpperCase();
}

/** Why a query cannot be merged across partitions, or `null` when it can. */
function unmergeableReason(upper: string): string | null {
  // A JOIN within a document is per-document work; combined with merging, the
  // merge would have to understand the flattened shape.
  if (/\bJOIN\b/.test(upper)) return "a JOIN combined with aggregation or ordering";
  if (upper.includes("AVG(")) return "AVG";

  const hasGroupBy = upper.includes(" GROUP BY ");
  const hasOrderBy = upper.includes(" ORDER BY ");
  if (hasGroupBy && hasOrderBy) return "GROUP BY together with ORDER BY";

  if (hasGroupBy) {
    const projections = upper.slice(upper.indexOf("SELECT ") + 7, upper.indexOf(" FROM "));
    const parts = projections.split(",");
    if (parts.length !== 2) return "GROUP BY with more than one aggregate";
    if (!parts[1].includes("COUNT(")) return "GROUP BY with a non-count aggregate";
    return null;
  }

  const hasAggregate = ["COUNT(", "SUM(", "MIN(", "MAX("].some((fn) => upper.includes(fn));
  if (hasAggregate && !upper.includes("SELECT VALUE ")) {
    return "an aggregate outside the SELECT VALUE form";
  }
  if (hasAggregate) {
    const projection = upper.slice(
      upper.indexOf("SELECT VALUE ") + 13,
      upper.indexOf(" FROM ") === -1 ? undefined : upper.indexOf(" FROM "),
    );
    if (projection.trimStart().startsWith("{") || (projection.match(/\(/g)?.length ?? 0) > 1) {
      return "more than one aggregate in one projection";
    }
  }

  if (upper.includes("SELECT DISTINCT ") && !upper.includes("SELECT DISTINCT VALUE ")) {
    return "DISTINCT outside the VALUE form";
  }
  if (hasOrderBy && upper.slice(upper.indexOf(" ORDER BY ")).includes(",")) {
    return "ORDER BY on more than one field";
  }

  return null;
}

/** Whether the shape needs partial results combined on the client. */
function needsMerging(upper: string): boolean {
  return (
    upper.includes(" GROUP BY ") ||
    upper.includes(" ORDER BY ") ||
    upper.includes("SELECT DISTINCT ") ||
    ["COUNT(", "SUM(", "MIN(", "MAX(", "AVG("].some((fn) => upper.includes(fn))
  );
}

/** Describes how the given query will run under the current scope. */
export function planQueryExecution(query: string, useCrossPartition: boolean): QueryExecutionPlan {
  // A query bound to one logical partition is executed in full by the backend,
  // aggregates included, so none of the cross-partition rules apply.
  if (!useCrossPartition) {
    return {
      mode: "single-partition",
      detail: "Runs against one logical partition, so Cosmos DB executes it in full.",
    };
  }

  const upper = normalize(query);
  if (upper === "") {
    return { mode: "gateway", detail: "Cosmos DB runs this across partitions." };
  }

  // OFFSET/LIMIT has to be applied after the partitions are combined, which
  // neither side can do, so it is refused even without an aggregate.
  if (/\bOFFSET\b/.test(upper)) {
    return {
      mode: "unsupported",
      detail:
        "Cosmos DB cannot fan out OFFSET/LIMIT, and it cannot be merged correctly here. Run it against a single partition key, or rewrite it.",
    };
  }

  if (!needsMerging(upper)) {
    return {
      mode: "gateway",
      detail: "A projection or filter, which Cosmos DB fans out across partitions itself.",
    };
  }

  const blocked = unmergeableReason(upper);
  if (blocked) {
    return {
      mode: "unsupported",
      detail: `Cosmos DB cannot fan out ${blocked}, and it cannot be merged correctly here. Run it against a single partition key, or rewrite it.`,
    };
  }

  return {
    mode: "merged",
    detail:
      "Runs once per physical partition and the partial results are combined here, so it costs RU in every partition.",
  };
}

/** Short label for the execution mode, for a badge. */
export function executionModeLabel(mode: QueryExecutionMode): string {
  switch (mode) {
    case "single-partition":
      return "single partition";
    case "gateway":
      return "cross-partition";
    case "merged":
      return "merged";
    case "unsupported":
      return "not supported";
  }
}
