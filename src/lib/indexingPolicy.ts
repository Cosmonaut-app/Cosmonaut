/**
 * Reading and checking a container's indexing policy before it is saved.
 *
 * A policy is edited as raw JSON because Cosmos DB keeps adding to its shape —
 * spatial indexes, composite indexes, vector indexes — and a form that only
 * understood today's fields would silently drop tomorrow's on save. The checks
 * here are therefore deliberately shallow: they catch what would be rejected or
 * would quietly destroy an existing policy, and leave everything else alone.
 */

export type IndexingMode = "consistent" | "lazy" | "none";

/** The modes Cosmos DB accepts, lowercased for comparison. */
const INDEXING_MODES: IndexingMode[] = ["consistent", "lazy", "none"];

export type IndexingPolicyCheck =
  | { ok: true; policy: Record<string, unknown> }
  | { ok: false; error: string };

/** Renders a policy for the editor, stable enough to diff against by string. */
export function formatIndexingPolicy(policy: unknown): string {
  return `${JSON.stringify(policy ?? {}, null, 2)}\n`;
}

function isPlainObject(value: unknown): value is Record<string, unknown> {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

/**
 * Checks the `includedPaths` / `excludedPaths` shape.
 *
 * Cosmos DB rejects a path entry without a `path` string, and an array of bare
 * strings — the shape people reach for first — is accepted by JSON.parse but
 * not by the service.
 */
function checkPaths(policy: Record<string, unknown>, field: string): string | null {
  const value = policy[field];
  if (value === undefined) return null;
  if (!Array.isArray(value)) return `"${field}" must be an array`;

  for (const [index, entry] of value.entries()) {
    if (!isPlainObject(entry)) {
      return `"${field}[${index}]" must be an object with a "path", such as { "path": "/*" }`;
    }
    if (typeof entry.path !== "string" || entry.path.trim() === "") {
      return `"${field}[${index}]" needs a non-empty "path"`;
    }
    if (!entry.path.startsWith("/")) {
      return `"${field}[${index}]" path must start with '/': ${entry.path}`;
    }
  }
  return null;
}

/**
 * Parses and checks edited policy text.
 *
 * Returns the parsed policy so the caller does not parse twice, and a single
 * message rather than a list — the editor shows one line, and the first problem
 * is the one worth fixing.
 */
export function checkIndexingPolicy(text: string): IndexingPolicyCheck {
  if (text.trim() === "") {
    return { ok: false, error: "Indexing policy cannot be empty" };
  }

  let parsed: unknown;
  try {
    parsed = JSON.parse(text);
  } catch (error) {
    // `String` rather than a check for Error: JSON.parse only ever throws a
    // SyntaxError, and its "SyntaxError: ..." prefix names the problem.
    return { ok: false, error: String(error) };
  }

  if (!isPlainObject(parsed)) {
    return { ok: false, error: "Indexing policy must be a JSON object" };
  }

  const mode = parsed.indexingMode;
  if (mode !== undefined) {
    if (typeof mode !== "string" || !INDEXING_MODES.includes(mode.toLowerCase() as IndexingMode)) {
      return {
        ok: false,
        error: `"indexingMode" must be one of ${INDEXING_MODES.join(", ")}`,
      };
    }
  }

  if (parsed.automatic !== undefined && typeof parsed.automatic !== "boolean") {
    return { ok: false, error: '"automatic" must be true or false' };
  }

  for (const field of ["includedPaths", "excludedPaths"]) {
    const error = checkPaths(parsed, field);
    if (error) return { ok: false, error };
  }

  return { ok: true, policy: parsed };
}

/** Whether edited text differs from the stored policy, ignoring formatting. */
export function hasPolicyChanges(text: string, stored: unknown): boolean {
  const check = checkIndexingPolicy(text);
  // Text that does not parse is a change by definition — there is something in
  // the editor that is not what was loaded.
  if (!check.ok) return true;
  return JSON.stringify(check.policy) !== JSON.stringify(stored ?? {});
}

/** One-line summary of a stored policy, for the tab header. */
export function describeIndexingPolicy(policy: unknown): string {
  if (!isPlainObject(policy)) return "No indexing policy";

  const mode = typeof policy.indexingMode === "string" ? policy.indexingMode : "consistent";
  const included = Array.isArray(policy.includedPaths) ? policy.includedPaths.length : 0;
  const excluded = Array.isArray(policy.excludedPaths) ? policy.excludedPaths.length : 0;
  const composite = Array.isArray(policy.compositeIndexes) ? policy.compositeIndexes.length : 0;
  const spatial = Array.isArray(policy.spatialIndexes) ? policy.spatialIndexes.length : 0;

  const parts = [mode, policy.automatic === false ? "manual" : "automatic"];
  parts.push(`${included} included`, `${excluded} excluded`);
  if (composite > 0) parts.push(`${composite} composite`);
  if (spatial > 0) parts.push(`${spatial} spatial`);
  return parts.join(" · ");
}
