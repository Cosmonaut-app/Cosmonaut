import { describe, expect, it } from "vitest";
import {
  checkIndexingPolicy,
  describeIndexingPolicy,
  formatIndexingPolicy,
  hasPolicyChanges,
} from "./indexingPolicy";

const DEFAULT_POLICY = {
  indexingMode: "consistent",
  automatic: true,
  includedPaths: [{ path: "/*" }],
  excludedPaths: [{ path: '/"_etag"/?' }],
};

/** The error of a failed check, or a failure if it unexpectedly passed. */
function errorOf(text: string): string {
  const result = checkIndexingPolicy(text);
  if (result.ok) throw new Error(`expected a rejection for: ${text}`);
  return result.error;
}

describe("formatIndexingPolicy", () => {
  it("renders indented JSON with a trailing newline", () => {
    expect(formatIndexingPolicy({ a: 1 })).toBe('{\n  "a": 1\n}\n');
  });

  it("renders a missing policy as an empty object", () => {
    expect(formatIndexingPolicy(null)).toBe("{}\n");
    expect(formatIndexingPolicy(undefined)).toBe("{}\n");
  });
});

describe("checkIndexingPolicy", () => {
  it("accepts a default policy", () => {
    const result = checkIndexingPolicy(formatIndexingPolicy(DEFAULT_POLICY));
    expect(result).toEqual({ ok: true, policy: DEFAULT_POLICY });
  });

  it("accepts fields it does not know about", () => {
    // Cosmos DB keeps extending the shape; rejecting the unfamiliar would make
    // the editor useless the moment a new index type ships.
    const result = checkIndexingPolicy(
      JSON.stringify({
        indexingMode: "consistent",
        compositeIndexes: [[{ path: "/a", order: "ascending" }]],
        vectorIndexes: [{ path: "/embedding", type: "quantizedFlat" }],
      }),
    );
    expect(result.ok).toBe(true);
  });

  it("reports malformed JSON", () => {
    expect(errorOf("{ not json")).toMatch(/JSON|Expected|token/i);
  });

  it("rejects an empty editor", () => {
    expect(errorOf("   ")).toMatch(/cannot be empty/);
  });

  it("rejects anything that is not an object", () => {
    expect(errorOf("[]")).toMatch(/must be a JSON object/);
    expect(errorOf('"consistent"')).toMatch(/must be a JSON object/);
    expect(errorOf("null")).toMatch(/must be a JSON object/);
  });

  it("checks the indexing mode against what Cosmos DB accepts", () => {
    expect(checkIndexingPolicy('{"indexingMode":"lazy"}').ok).toBe(true);
    expect(checkIndexingPolicy('{"indexingMode":"none"}').ok).toBe(true);
    // The service is case-insensitive here, and the portal writes it capitalised.
    expect(checkIndexingPolicy('{"indexingMode":"Consistent"}').ok).toBe(true);
    expect(errorOf('{"indexingMode":"eventual"}')).toMatch(/consistent, lazy, none/);
    expect(errorOf('{"indexingMode":2}')).toMatch(/consistent, lazy, none/);
  });

  it("requires automatic to be a boolean", () => {
    expect(errorOf('{"automatic":"true"}')).toMatch(/true or false/);
  });

  it("rejects paths that are not objects carrying a path", () => {
    // An array of bare strings is the shape people reach for first, and it
    // parses as JSON while being rejected by the service.
    expect(errorOf('{"includedPaths":["/*"]}')).toMatch(/must be an object with a "path"/);
    expect(errorOf('{"includedPaths":{}}')).toMatch(/must be an array/);
    expect(errorOf('{"excludedPaths":[{}]}')).toMatch(/needs a non-empty "path"/);
    expect(errorOf('{"excludedPaths":[{"path":"  "}]}')).toMatch(/needs a non-empty "path"/);
  });

  it("requires a path to start with a slash", () => {
    expect(errorOf('{"includedPaths":[{"path":"name/?"}]}')).toMatch(/must start with '\/'/);
  });

  it("names the offending entry by index", () => {
    expect(errorOf('{"includedPaths":[{"path":"/*"},{"path":"bad"}]}')).toMatch(
      /includedPaths\[1\]/,
    );
  });

  it("leaves paths alone when the field is absent", () => {
    expect(checkIndexingPolicy('{"indexingMode":"none"}').ok).toBe(true);
  });
});

describe("hasPolicyChanges", () => {
  it("ignores reformatting", () => {
    expect(hasPolicyChanges(JSON.stringify(DEFAULT_POLICY), DEFAULT_POLICY)).toBe(false);
    expect(hasPolicyChanges(formatIndexingPolicy(DEFAULT_POLICY), DEFAULT_POLICY)).toBe(false);
  });

  it("notices an edit", () => {
    expect(hasPolicyChanges('{"indexingMode":"none"}', DEFAULT_POLICY)).toBe(true);
  });

  it("treats unparseable text as a change", () => {
    // There is something in the editor that is not what was loaded, so Revert
    // has to stay available.
    expect(hasPolicyChanges("{ broken", DEFAULT_POLICY)).toBe(true);
  });

  it("compares an absent stored policy against an empty object", () => {
    expect(hasPolicyChanges("{}", null)).toBe(false);
    expect(hasPolicyChanges('{"indexingMode":"none"}', null)).toBe(true);
  });
});

describe("describeIndexingPolicy", () => {
  it("summarises mode, automation and path counts", () => {
    expect(describeIndexingPolicy(DEFAULT_POLICY)).toBe(
      "consistent · automatic · 1 included · 1 excluded",
    );
  });

  it("calls out manual indexing", () => {
    expect(describeIndexingPolicy({ ...DEFAULT_POLICY, automatic: false })).toMatch(/manual/);
  });

  it("counts composite and spatial indexes only when present", () => {
    expect(
      describeIndexingPolicy({
        ...DEFAULT_POLICY,
        compositeIndexes: [[{ path: "/a" }], [{ path: "/b" }]],
        spatialIndexes: [{ path: "/loc/*" }],
      }),
    ).toBe("consistent · automatic · 1 included · 1 excluded · 2 composite · 1 spatial");
  });

  it("assumes the default mode when none is stored", () => {
    expect(describeIndexingPolicy({})).toBe("consistent · automatic · 0 included · 0 excluded");
  });

  it("says so when there is no policy at all", () => {
    expect(describeIndexingPolicy(null)).toBe("No indexing policy");
    expect(describeIndexingPolicy([])).toBe("No indexing policy");
  });
});
