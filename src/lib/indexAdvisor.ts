/**
 * Suggests indexing policy changes for the query in the active tab.
 *
 * The rules follow what Cosmos DB's index actually does, which is narrower than
 * "index everything the query mentions":
 *
 * - Only paths a query *filters, joins, groups or sorts* on are worth indexing.
 *   A projected path costs write RU to index and is never looked up.
 * - A single-property ORDER BY is served by that property's range index. A
 *   composite index is only required from two properties up.
 * - A composite index serves its exact order and the full reverse of it, so
 *   `[a ASC, b ASC]` already answers `ORDER BY a DESC, b DESC`.
 *
 * Suggesting anything else means paying write RU for an index nothing reads.
 */

type OrderField = {
  path: string;
  order: "ascending" | "descending";
};

export type IndexAdvisorDiff = {
  addedIncludedPaths: string[];
  addedExcludedPaths: string[];
  addedCompositeIndexes: string[][];
};

export type IndexAdvisorSuggestion = {
  suggestedPolicy: Record<string, unknown>;
  diff: IndexAdvisorDiff;
  notes: string[];
};

type QuerySignals = {
  /** Paths the query filters, joins, groups or sorts on. */
  referencedPaths: string[];
  orderBy: OrderField[];
  /** The alias the FROM clause bound, used to recognise `alias.path`. */
  alias: string;
};

function unique<T>(values: T[]): T[] {
  return [...new Set(values)];
}

/**
 * Blanks out string literals.
 *
 * Without this, `WHERE c.name = 'c.city'` reads as a reference to `city` and
 * the advisor proposes an index for a path that does not exist. Cosmos escapes
 * a quote by doubling it, and the replacement keeps the literal's length so
 * every other offset in the query still lines up.
 */
function stripStringLiterals(query: string): string {
  return query.replace(/'(?:[^']|'')*'/g, (literal) => `'${" ".repeat(literal.length - 2)}'`);
}

/**
 * The alias the query binds its documents to.
 *
 * `FROM c`, `FROM items i`, `FROM items AS i` and `FROM c IN c.tags` all bind
 * something other than a fixed `c`, and matching `c.` alone found nothing at
 * all in the two thirds of queries that do not happen to use it.
 */
export function detectAlias(query: string): string {
  const from = query.match(/\bFROM\s+([A-Za-z_]\w*)(?:\s+(?:AS\s+)?([A-Za-z_]\w*))?(?=\s|$|\)|,)/i);
  if (!from) return "c";

  const [, first, second] = from;
  // The word after the source is only an alias when it is not the next clause:
  // `FROM c WHERE ...` binds `c`, not `WHERE`. `FROM x IN ...` binds `x` too.
  const AFTER_SOURCE = /^(WHERE|ORDER|GROUP|JOIN|OFFSET|LIMIT|IN|VALUE|SELECT|UNION)$/i;
  if (!second || AFTER_SOURCE.test(second)) return first;
  return second;
}

/** The clauses whose paths the index is actually consulted for. */
const LOOKUP_CLAUSES =
  /\b(WHERE|ORDER\s+BY|GROUP\s+BY|JOIN)\b([\s\S]*?)(?=\bWHERE\b|\bORDER\s+BY\b|\bGROUP\s+BY\b|\bJOIN\b|\bOFFSET\b|\bLIMIT\b|$)/gi;

function lookupClauses(query: string): string {
  return [...query.matchAll(LOOKUP_CLAUSES)].map((match) => match[2]).join(" ");
}

function normalizePath(path: string): string {
  const cleaned = path.replace(/^\/+/, "").replace(/\?$/, "").replace(/\/+$/, "");
  if (!cleaned) return "/*";
  return `/${cleaned.replace(/\./g, "/")}/?`;
}

function parseReferencedPaths(query: string, alias: string): string[] {
  const regex = new RegExp(`\\b${alias}\\.([A-Za-z_][\\w]*(?:\\.[A-Za-z_][\\w]*)*)\\b`, "g");
  const paths: string[] = [];
  for (const match of query.matchAll(regex)) {
    paths.push(normalizePath(match[1]));
  }
  return unique(paths);
}

function parseOrderBy(query: string, alias: string): OrderField[] {
  const orderByMatch = query.match(/\bORDER\s+BY\s+([\s\S]*?)(?:\bOFFSET\b|\bLIMIT\b|$)/i);
  if (!orderByMatch) return [];
  const segment = orderByMatch[1];
  const clauses = segment
    .split(",")
    .map((part) => part.trim())
    .filter(Boolean);

  const fieldPattern = new RegExp(
    `\\b${alias}\\.([A-Za-z_][\\w]*(?:\\.[A-Za-z_][\\w]*)*)\\b(?:\\s+(ASC|DESC))?`,
    "i",
  );

  const result: OrderField[] = [];
  for (const clause of clauses) {
    const m = clause.match(fieldPattern);
    if (!m) continue;
    result.push({
      path: normalizePath(m[1]),
      order: m[2]?.toUpperCase() === "DESC" ? "descending" : "ascending",
    });
  }
  return result;
}

function extractSignals(rawQuery: string): QuerySignals {
  const query = stripStringLiterals(rawQuery);
  const alias = detectAlias(query);
  return {
    // Only the clauses the index is consulted for: a path that appears solely
    // in the projection is read off the document, never looked up.
    referencedPaths: parseReferencedPaths(lookupClauses(query), alias),
    orderBy: parseOrderBy(query, alias),
    alias,
  };
}

function getPathEntries(
  policy: Record<string, unknown>,
  key: "includedPaths" | "excludedPaths",
): string[] {
  const list = policy[key];
  if (!Array.isArray(list)) return [];
  return list
    .map((entry) => {
      if (!entry || typeof entry !== "object") return null;
      const value = (entry as Record<string, unknown>).path;
      return typeof value === "string" ? value : null;
    })
    .filter((value): value is string => !!value);
}

function flipped(order: unknown): string {
  return order === "descending" ? "ascending" : "descending";
}

/**
 * Whether the policy already answers this sort.
 *
 * Cosmos DB serves a composite index in its declared order and in the full
 * reverse of it, so `[a ASC, b ASC]` covers `ORDER BY a DESC, b DESC`. Adding
 * the mirror image buys nothing and is charged on every write.
 */
function hasCompositeIndex(policy: Record<string, unknown>, fields: OrderField[]): boolean {
  const composite = policy.compositeIndexes;
  if (!Array.isArray(composite) || fields.length === 0) return false;

  return composite.some((item) => {
    if (!Array.isArray(item) || item.length !== fields.length) return false;

    const entries = item.map((entry) =>
      entry && typeof entry === "object" ? (entry as Record<string, unknown>) : null,
    );
    if (entries.some((entry) => entry === null)) return false;

    const pathsMatch = entries.every((entry, idx) => entry?.path === fields[idx].path);
    if (!pathsMatch) return false;

    const sameOrder = entries.every((entry, idx) => entry?.order === fields[idx].order);
    const reversedOrder = entries.every(
      (entry, idx) => entry?.order === flipped(fields[idx].order),
    );
    return sameOrder || reversedOrder;
  });
}

function defaultRangeIndexes() {
  return [
    { kind: "Range", dataType: "String", precision: -1 },
    { kind: "Range", dataType: "Number", precision: -1 },
  ];
}

export function buildIndexAdvisorSuggestion(
  query: string,
  currentPolicyInput: Record<string, unknown>,
): IndexAdvisorSuggestion {
  const signals = extractSignals(query);
  const currentPolicy = structuredClone(currentPolicyInput);
  const policy = currentPolicy as Record<string, unknown>;
  const notes: string[] = [];

  if (!Array.isArray(policy.includedPaths)) {
    policy.includedPaths = [{ path: "/*" }];
  }
  if (!Array.isArray(policy.excludedPaths)) {
    policy.excludedPaths = [];
  }
  if (!Array.isArray(policy.compositeIndexes)) {
    policy.compositeIndexes = [];
  }
  if (!("automatic" in policy)) {
    policy.automatic = true;
  }
  if (!("indexingMode" in policy)) {
    policy.indexingMode = "consistent";
  }

  const addedIncludedPaths: string[] = [];
  const addedExcludedPaths: string[] = [];
  const addedCompositeIndexes: string[][] = [];

  const included = getPathEntries(policy, "includedPaths");
  const excluded = getPathEntries(policy, "excludedPaths");
  const hasWildcardInclude = included.includes("/*");

  if (!excluded.includes('/"_etag"/?')) {
    (policy.excludedPaths as Array<Record<string, unknown>>).push({ path: '/"_etag"/?' });
    addedExcludedPaths.push('/"_etag"/?');
  }

  if (!hasWildcardInclude) {
    for (const path of signals.referencedPaths) {
      if (included.includes(path)) continue;
      (policy.includedPaths as Array<Record<string, unknown>>).push({
        path,
        indexes: defaultRangeIndexes(),
      });
      addedIncludedPaths.push(path);
    }
  } else if (signals.referencedPaths.length > 0) {
    notes.push(
      "Container currently indexes wildcard path `/*`; no include-path additions required for this query.",
    );
  }

  if (signals.orderBy.length >= 2) {
    if (hasCompositeIndex(policy, signals.orderBy)) {
      notes.push("An existing composite index already covers this sort.");
    } else {
      (policy.compositeIndexes as Array<Array<Record<string, unknown>>>).push(
        signals.orderBy.map((field) => ({ path: field.path, order: field.order })),
      );
      addedCompositeIndexes.push(signals.orderBy.map((field) => `${field.path} ${field.order}`));
      notes.push("Added composite index for the multi-property ORDER BY.");
    }
  } else if (signals.orderBy.length === 1) {
    // A composite index of one property is not what serves a single-property
    // sort — the range index on that property is — so proposing one would be
    // write cost for nothing.
    notes.push(
      `Single-property ORDER BY on ${signals.orderBy[0].path} is served by its range index; no composite index needed.`,
    );
  } else {
    notes.push("No ORDER BY clause found; composite index suggestion skipped.");
  }

  if (signals.referencedPaths.length === 0) {
    notes.push(
      `No filter, join, group or sort references to \`${signals.alias}.<field>\` were found; review the policy manually.`,
    );
  }

  return {
    suggestedPolicy: policy,
    diff: {
      addedIncludedPaths,
      addedExcludedPaths,
      addedCompositeIndexes,
    },
    notes,
  };
}
