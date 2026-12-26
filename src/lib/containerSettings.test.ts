import { describe, expect, it } from "vitest";
import type { ContainerSettings } from "@/lib/types";
import {
  describeTtl,
  hasSettingsChanges,
  isHierarchicallyPartitioned,
  MAX_TTL_SECONDS,
  partitionKeySummary,
  type TtlSelection,
  ttlSelectionFromSettings,
  ttlToDefaultTtl,
  validateTtl,
} from "./containerSettings";

function settings(overrides: Partial<ContainerSettings> = {}): ContainerSettings {
  return {
    id: "items",
    partition_key_paths: ["/partitionKey"],
    default_ttl: null,
    client_encryption_policy: null,
    partition_key_kind: "Hash",
    partition_key_version: 2,
    geospatial_type: "geography",
    ...overrides,
  };
}

describe("ttlSelectionFromSettings", () => {
  it("reads an absent TTL as off", () => {
    expect(ttlSelectionFromSettings(null).mode).toBe("off");
    expect(ttlSelectionFromSettings(undefined).mode).toBe("off");
  });

  it("reads -1 as on with no default expiry", () => {
    expect(ttlSelectionFromSettings(-1).mode).toBe("on_no_default");
  });

  it("reads a positive value as on with that expiry", () => {
    expect(ttlSelectionFromSettings(3600)).toEqual({ mode: "on", seconds: 3600 });
  });
});

describe("ttlToDefaultTtl", () => {
  it("maps each mode back onto what Cosmos DB stores", () => {
    expect(ttlToDefaultTtl({ mode: "off", seconds: 3600 })).toBeNull();
    expect(ttlToDefaultTtl({ mode: "on_no_default", seconds: 3600 })).toBe(-1);
    expect(ttlToDefaultTtl({ mode: "on", seconds: 90 })).toBe(90);
  });

  it("round-trips a stored value", () => {
    for (const stored of [null, -1, 1, 3600, MAX_TTL_SECONDS]) {
      expect(ttlToDefaultTtl(ttlSelectionFromSettings(stored))).toBe(stored);
    }
  });
});

describe("validateTtl", () => {
  const on = (seconds: number): TtlSelection => ({ mode: "on", seconds });

  it("accepts a value inside the supported range", () => {
    expect(validateTtl(on(1))).toBeNull();
    expect(validateTtl(on(MAX_TTL_SECONDS))).toBeNull();
  });

  it("rejects zero, negatives and fractions", () => {
    expect(validateTtl(on(0))).toMatch(/at least 1 second/);
    expect(validateTtl(on(-5))).toMatch(/at least 1 second/);
    expect(validateTtl(on(1.5))).toMatch(/whole number/);
  });

  it("rejects a cleared field rather than reading it as off", () => {
    expect(validateTtl(on(Number.NaN))).toMatch(/whole number/);
  });

  it("rejects a value past the 32-bit ceiling", () => {
    expect(validateTtl(on(MAX_TTL_SECONDS + 1))).toMatch(/cannot exceed/);
  });

  it("ignores the seconds field in the other modes", () => {
    expect(validateTtl({ mode: "off", seconds: Number.NaN })).toBeNull();
    expect(validateTtl({ mode: "on_no_default", seconds: 0 })).toBeNull();
  });
});

describe("describeTtl", () => {
  it("names each state", () => {
    expect(describeTtl(null)).toBe("Off");
    expect(describeTtl(-1)).toBe("On (no default)");
    expect(describeTtl(3600)).toBe("3,600 seconds");
  });
});

describe("partition key summary", () => {
  it("mirrors the portal wording for a single key", () => {
    expect(partitionKeySummary(settings())).toBe("Non-hierarchically partitioned container.");
    expect(isHierarchicallyPartitioned(settings())).toBe(false);
  });

  it("counts the levels of a hierarchical key", () => {
    const hierarchical = settings({ partition_key_paths: ["/tenantId", "/userId"] });
    expect(partitionKeySummary(hierarchical)).toBe(
      "Hierarchically partitioned container (2 levels).",
    );
    expect(isHierarchicallyPartitioned(hierarchical)).toBe(true);
  });

  it("reports missing metadata instead of claiming a shape", () => {
    expect(partitionKeySummary(settings({ partition_key_paths: [] }))).toBe(
      "No partition key metadata.",
    );
  });
});

describe("hasSettingsChanges", () => {
  it("is false while the form matches what is stored", () => {
    expect(hasSettingsChanges(settings(), { mode: "off", seconds: 3600 }, "geography")).toBe(false);
    expect(
      hasSettingsChanges(
        settings({ default_ttl: -1 }),
        { mode: "on_no_default", seconds: 1 },
        "geography",
      ),
    ).toBe(false);
  });

  it("notices a TTL or geospatial edit", () => {
    expect(hasSettingsChanges(settings(), { mode: "on", seconds: 60 }, "geography")).toBe(true);
    expect(hasSettingsChanges(settings(), { mode: "off", seconds: 3600 }, "geometry")).toBe(true);
  });

  it("treats an undefined stored TTL as off, not as a change", () => {
    expect(
      hasSettingsChanges(
        settings({ default_ttl: undefined }),
        { mode: "off", seconds: 1 },
        "geography",
      ),
    ).toBe(false);
  });
});
