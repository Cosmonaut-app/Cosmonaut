import { describe, expect, it } from "vitest";
import { buildIndexAdvisorSuggestion } from "./indexAdvisor";

/** A policy that indexes everything, which is the Cosmos DB default. */
const wildcardPolicy = () => ({
  indexingMode: "consistent",
  automatic: true,
  includedPaths: [{ path: "/*" }],
  excludedPaths: [],
  compositeIndexes: [],
});

/** A policy that indexes nothing, so include-path suggestions are exercised. */
const emptyPolicy = () => ({
  indexingMode: "consistent",
  automatic: true,
  includedPaths: [] as Array<Record<string, unknown>>,
  excludedPaths: [] as Array<Record<string, unknown>>,
  compositeIndexes: [] as Array<Array<Record<string, unknown>>>,
});

const pathsOf = (policy: Record<string, unknown>, key: string) =>
  (policy[key] as Array<{ path: string }>).map((entry) => entry.path);

describe("buildIndexAdvisorSuggestion", () => {
  describe("policy normalization", () => {
    it("fills in every missing policy section", () => {
      const { suggestedPolicy } = buildIndexAdvisorSuggestion("SELECT * FROM c", {});

      expect(suggestedPolicy.indexingMode).toBe("consistent");
      expect(suggestedPolicy.automatic).toBe(true);
      expect(suggestedPolicy.includedPaths).toEqual([{ path: "/*" }]);
      expect(Array.isArray(suggestedPolicy.compositeIndexes)).toBe(true);
    });

    it("does not mutate the caller's policy", () => {
      const original = wildcardPolicy();
      const snapshot = structuredClone(original);

      buildIndexAdvisorSuggestion("SELECT * FROM c WHERE c.a = 1", original);

      expect(original).toEqual(snapshot);
    });

    it("preserves an existing non-default indexing mode", () => {
      const { suggestedPolicy } = buildIndexAdvisorSuggestion("SELECT * FROM c", {
        indexingMode: "none",
        automatic: false,
      });

      expect(suggestedPolicy.indexingMode).toBe("none");
      expect(suggestedPolicy.automatic).toBe(false);
    });
  });

  describe("_etag exclusion", () => {
    it("excludes _etag, which is never usefully indexed", () => {
      const { suggestedPolicy, diff } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c",
        wildcardPolicy(),
      );

      expect(pathsOf(suggestedPolicy, "excludedPaths")).toContain('/"_etag"/?');
      expect(diff.addedExcludedPaths).toEqual(['/"_etag"/?']);
    });

    it("does not re-add _etag when already excluded", () => {
      const policy = { ...wildcardPolicy(), excludedPaths: [{ path: '/"_etag"/?' }] };

      const { suggestedPolicy, diff } = buildIndexAdvisorSuggestion("SELECT * FROM c", policy);

      expect(pathsOf(suggestedPolicy, "excludedPaths")).toEqual(['/"_etag"/?']);
      expect(diff.addedExcludedPaths).toEqual([]);
    });
  });

  describe("referenced path detection", () => {
    it("adds an include path for each filtered field", () => {
      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT c.id FROM c WHERE c.tenantId = 't1'",
        emptyPolicy(),
      );

      expect(diff.addedIncludedPaths).toEqual(["/tenantId/?"]);
    });

    it("leaves projected-only fields out", () => {
      // The index is never consulted for a path the query only returns; adding
      // it is write cost for nothing.
      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT c.id, c.name, c.address FROM c WHERE c.tenantId = 't1'",
        emptyPolicy(),
      );

      expect(diff.addedIncludedPaths).toEqual(["/tenantId/?"]);
    });

    it("indexes the paths a join, group or sort looks up", () => {
      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT c.total FROM c JOIN t IN c.tags WHERE c.status = 'open' GROUP BY c.region ORDER BY c.createdAt",
        emptyPolicy(),
      );

      expect(diff.addedIncludedPaths).toContain("/status/?");
      expect(diff.addedIncludedPaths).toContain("/region/?");
      expect(diff.addedIncludedPaths).toContain("/createdAt/?");
      expect(diff.addedIncludedPaths).not.toContain("/total/?");
    });

    it("reads the alias the query actually binds", () => {
      // Matching a hardcoded `c.` found nothing in a query written any other
      // way, and the advisor reported that it could detect no references.
      const aliased = buildIndexAdvisorSuggestion(
        "SELECT * FROM items i WHERE i.tenantId = 't1'",
        emptyPolicy(),
      );
      expect(aliased.diff.addedIncludedPaths).toEqual(["/tenantId/?"]);

      const asAliased = buildIndexAdvisorSuggestion(
        "SELECT * FROM items AS i WHERE i.tenantId = 't1'",
        emptyPolicy(),
      );
      expect(asAliased.diff.addedIncludedPaths).toEqual(["/tenantId/?"]);
    });

    it("ignores field references inside string literals", () => {
      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c WHERE c.name = 'c.city'",
        emptyPolicy(),
      );

      expect(diff.addedIncludedPaths).toEqual(["/name/?"]);
    });

    it("converts dotted references into nested index paths", () => {
      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c WHERE c.address.city = 'Seattle'",
        emptyPolicy(),
      );

      expect(diff.addedIncludedPaths).toContain("/address/city/?");
    });

    it("deduplicates repeated references", () => {
      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT c.a FROM c WHERE c.a = 1 AND c.a < 5",
        emptyPolicy(),
      );

      expect(diff.addedIncludedPaths.filter((p) => p === "/a/?")).toHaveLength(1);
    });

    it("skips paths the policy already includes", () => {
      const policy = { ...emptyPolicy(), includedPaths: [{ path: "/tenantId/?" }] };

      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c WHERE c.tenantId = 't1'",
        policy,
      );

      expect(diff.addedIncludedPaths).not.toContain("/tenantId/?");
    });

    it("adds no include paths when the wildcard already covers them", () => {
      const { diff, notes } = buildIndexAdvisorSuggestion(
        "SELECT c.a FROM c WHERE c.b = 1",
        wildcardPolicy(),
      );

      expect(diff.addedIncludedPaths).toEqual([]);
      expect(notes.join(" ")).toMatch(/wildcard path/);
    });

    it("notes when no lookup references could be detected", () => {
      const { notes } = buildIndexAdvisorSuggestion("SELECT VALUE COUNT(1) FROM c", emptyPolicy());
      expect(notes.join(" ")).toMatch(/No filter, join, group or sort references/);
    });
  });

  describe("ORDER BY composite indexes", () => {
    it("leaves a single-property sort to its range index", () => {
      // Cosmos DB serves ORDER BY on one property from that property's range
      // index. A one-property composite index is charged on every write and
      // read by nothing.
      const { diff, suggestedPolicy, notes } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c ORDER BY c.createdAt DESC",
        wildcardPolicy(),
      );

      expect(diff.addedCompositeIndexes).toEqual([]);
      expect(suggestedPolicy.compositeIndexes).toEqual([]);
      expect(notes.join(" ")).toMatch(/served by its range index/);
    });

    it("defaults to ascending when no direction is given", () => {
      const { suggestedPolicy } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c ORDER BY c.tenantId, c.createdAt",
        wildcardPolicy(),
      );

      expect(suggestedPolicy.compositeIndexes).toEqual([
        [
          { path: "/tenantId/?", order: "ascending" },
          { path: "/createdAt/?", order: "ascending" },
        ],
      ]);
    });

    it("preserves field order and direction for multi-field sorts", () => {
      const { suggestedPolicy } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c ORDER BY c.tenantId ASC, c.createdAt DESC",
        wildcardPolicy(),
      );

      expect(suggestedPolicy.compositeIndexes).toEqual([
        [
          { path: "/tenantId/?", order: "ascending" },
          { path: "/createdAt/?", order: "descending" },
        ],
      ]);
    });

    it("stops parsing the sort list at OFFSET", () => {
      const { suggestedPolicy } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c ORDER BY c.tenantId ASC, c.createdAt DESC OFFSET 10 LIMIT 5",
        wildcardPolicy(),
      );

      expect(suggestedPolicy.compositeIndexes).toEqual([
        [
          { path: "/tenantId/?", order: "ascending" },
          { path: "/createdAt/?", order: "descending" },
        ],
      ]);
    });

    it("does not duplicate an equivalent existing composite index", () => {
      const policy = {
        ...wildcardPolicy(),
        compositeIndexes: [
          [
            { path: "/tenantId/?", order: "ascending" },
            { path: "/createdAt/?", order: "descending" },
          ],
        ],
      };

      const { diff, suggestedPolicy } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c ORDER BY c.tenantId ASC, c.createdAt DESC",
        policy,
      );

      expect(diff.addedCompositeIndexes).toEqual([]);
      expect(suggestedPolicy.compositeIndexes).toHaveLength(1);
    });

    it("treats a fully reversed composite index as already covering the sort", () => {
      // Cosmos DB reads a composite index in its declared order and in the full
      // reverse of it, so the mirror image is a second index nothing reads.
      const policy = {
        ...wildcardPolicy(),
        compositeIndexes: [
          [
            { path: "/tenantId/?", order: "descending" },
            { path: "/createdAt/?", order: "ascending" },
          ],
        ],
      };

      const { diff, notes } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c ORDER BY c.tenantId ASC, c.createdAt DESC",
        policy,
      );

      expect(diff.addedCompositeIndexes).toEqual([]);
      expect(notes.join(" ")).toMatch(/already covers this sort/);
    });

    it("adds an index when only one property's direction differs", () => {
      // A partial flip is a different index: Cosmos can use the exact order or
      // the complete reverse, nothing in between.
      const policy = {
        ...wildcardPolicy(),
        compositeIndexes: [
          [
            { path: "/tenantId/?", order: "ascending" },
            { path: "/createdAt/?", order: "ascending" },
          ],
        ],
      };

      const { diff } = buildIndexAdvisorSuggestion(
        "SELECT * FROM c ORDER BY c.tenantId ASC, c.createdAt DESC",
        policy,
      );

      expect(diff.addedCompositeIndexes).toHaveLength(1);
    });

    it("notes when there is no ORDER BY to optimize", () => {
      const { diff, notes } = buildIndexAdvisorSuggestion("SELECT * FROM c", wildcardPolicy());

      expect(diff.addedCompositeIndexes).toEqual([]);
      expect(notes.join(" ")).toMatch(/No ORDER BY clause/);
    });

    it("matches ORDER BY case-insensitively", () => {
      const { diff } = buildIndexAdvisorSuggestion(
        "select * from c order by c.tenantId asc, c.createdAt desc",
        wildcardPolicy(),
      );

      expect(diff.addedCompositeIndexes).toHaveLength(1);
    });
  });
});
