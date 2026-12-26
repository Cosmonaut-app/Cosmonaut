/**
 * Pure helpers backing the query toolbar.
 *
 * Extracted from the component so the SQL-building and RU-estimation rules can
 * be tested directly — a wrong `escapeSqlString` is a query-injection bug, and
 * it should not require rendering a toolbar to catch.
 */

export type RuEstimate = { low: number; high: number };

/** Escapes a value for embedding in a single-quoted Cosmos DB SQL literal. */
export function escapeSqlString(value: string): string {
  return value.replace(/'/g, "''");
}

/**
 * Converts a partition key path ("/tenantId", "/a/b") to its SQL accessor.
 *
 * Falls back to `c.id`, which every Cosmos document has, when the path is empty.
 */
export function pkPathToField(pkPath: string): string {
  const parts = pkPath.split("/").filter(Boolean);
  return parts.length > 0 ? `c.${parts.join(".")}` : "c.id";
}

/**
 * Rough RU cost band for a query, used to warn before an expensive run.
 *
 * This is a heuristic on query shape, not a server-side estimate: cross-partition
 * fan-out, `SELECT *`, sorting, grouping, and joins each raise the band, while a
 * selective `WHERE` lowers it.
 */
export function estimateRu(
  query: string,
  useCrossPartition: boolean,
  maxItems: number,
): RuEstimate {
  const normalized = query.toUpperCase();
  const hasWhere = /\bWHERE\b/.test(normalized);

  let base = useCrossPartition ? 7 : 2.5;
  if (hasWhere) base -= 0.7;
  else base += 1.5;
  if (/\bSELECT\s+\*/.test(normalized)) base += 2.2;
  if (/\bORDER\s+BY\b/.test(normalized)) base += 2.5;
  if (/\bGROUP\s+BY\b/.test(normalized)) base += 3.5;
  if (/\bJOIN\b/.test(normalized)) base += 4.0;

  const itemFactor = Math.max(0.8, Math.min(3.2, maxItems / 100));
  const low = Math.max(1, Math.round(base * itemFactor));
  const high = Math.max(low + 2, Math.round(low * 2.2));
  return { low, high };
}

/**
 * Whether a field path is safe to splice into a query unquoted.
 *
 * Cosmos DB has no bind parameters for identifiers, so a field name typed into
 * the toolbar is concatenated into the SQL. Accepting only dotted identifiers
 * (and array indexes) keeps a stray quote or bracket from ending the expression
 * and starting something else.
 */
export function isSafeFieldPath(path: string): boolean {
  const trimmed = path.trim().replace(/^\//, "");
  if (trimmed === "") return false;
  return trimmed.split(".").every((segment) => /^[A-Za-z_][A-Za-z0-9_]*(\[\d+\])*$/.test(segment));
}

/**
 * Converts a user-typed field path to its SQL accessor.
 *
 * Accepts both the JSON-pointer style used for partition keys ("/tenantId") and
 * plain dotted paths ("address.city"). Returns `null` for anything that would
 * not be safe to splice in, so callers report it instead of building the query.
 */
export function fieldPathToAccessor(path: string): string | null {
  if (!isSafeFieldPath(path)) return null;
  return `c.${path.trim().replace(/^\//, "").split("/").join(".")}`;
}

/** Counts every document in the container. */
export function countAllQuery(): string {
  return "SELECT VALUE COUNT(1) FROM c";
}

/**
 * Counts documents grouped by a field.
 *
 * `COUNT(1)` rather than `COUNT(c.field)`, which would skip documents where the
 * field is missing and quietly under-report the group.
 */
export function countByFieldQuery(accessor: string): string {
  return `SELECT ${accessor} AS value, COUNT(1) AS count FROM c GROUP BY ${accessor}`;
}

/** The distinct values a field takes. */
export function distinctValuesQuery(accessor: string): string {
  return `SELECT DISTINCT VALUE ${accessor} FROM c`;
}

/** Min, max, average, sum and count for a numeric field, as one row. */
export function fieldStatsQuery(accessor: string): string {
  return (
    `SELECT VALUE { "count": COUNT(1), "min": MIN(${accessor}), "max": MAX(${accessor}), ` +
    `"avg": AVG(${accessor}), "sum": SUM(${accessor}) } FROM c`
  );
}

/** Documents where the field is absent — the usual first step of a schema audit. */
export function missingFieldQuery(accessor: string): string {
  return `SELECT * FROM c WHERE NOT IS_DEFINED(${accessor})`;
}

/** Seconds in a day, the unit Cosmos DB's `_ts` counts in. */
const SECONDS_PER_DAY = 86_400;

/**
 * Documents written in the last `days` days, newest first.
 *
 * The cutoff is resolved to an epoch second here rather than left as a
 * `GetCurrentDateTime()` expression: a literal is what lets the index serve the
 * range, and it also makes the query mean the same thing when it is saved and
 * re-run later.
 */
export function recentDocumentsQuery(days: number, now: number = Date.now()): string {
  const cutoff = Math.floor(now / 1000) - Math.floor(days) * SECONDS_PER_DAY;
  return `SELECT * FROM c WHERE c._ts >= ${cutoff} ORDER BY c._ts DESC`;
}

/** Counts documents written in the last `days` days. */
export function recentCountQuery(days: number, now: number = Date.now()): string {
  const cutoff = Math.floor(now / 1000) - Math.floor(days) * SECONDS_PER_DAY;
  return `SELECT VALUE COUNT(1) FROM c WHERE c._ts >= ${cutoff}`;
}

/** Favorite key for a query saved on the backend. */
export function savedFavoriteKey(id: string): string {
  return `saved:${id}`;
}

/**
 * Favorite key for an entry in local history, which has no server-side id.
 *
 * The query text is normalized so the same query favorited from two runs maps to
 * one key.
 */
export function historyFavoriteKey(
  connectionId: string,
  database: string,
  container: string,
  query: string,
): string {
  return `history:${connectionId}:${database}:${container}:${query.trim().toLowerCase()}`;
}
