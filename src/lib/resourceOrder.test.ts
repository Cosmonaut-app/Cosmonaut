import { describe, expect, it } from "vitest";
import { compareResourceIds, sortResourcesById } from "./resourceOrder";

const ids = (resources: { id: string }[]) => resources.map((r) => r.id);
const asResources = (names: string[]) => names.map((id) => ({ id }));

describe("compareResourceIds", () => {
  it("orders alphabetically", () => {
    expect(compareResourceIds("audit", "billing")).toBeLessThan(0);
    expect(compareResourceIds("billing", "audit")).toBeGreaterThan(0);
  });

  it("ignores case rather than sorting capitals first", () => {
    expect(compareResourceIds("Orders", "audit")).toBeGreaterThan(0);
  });

  it("orders embedded numbers by value", () => {
    expect(compareResourceIds("shard-2", "shard-10")).toBeLessThan(0);
  });

  it("breaks a case-only tie deterministically", () => {
    // Cosmos DB allows "Items" and "items" side by side; without a tiebreak the
    // two would keep whatever order the service returned.
    expect(compareResourceIds("Items", "items")).toBeLessThan(0);
    expect(compareResourceIds("items", "Items")).toBeGreaterThan(0);
    expect(compareResourceIds("items", "items")).toBe(0);
  });
});

describe("sortResourcesById", () => {
  it("sorts by id", () => {
    expect(ids(sortResourcesById(asResources(["orders", "audit", "billing"])))).toEqual([
      "audit",
      "billing",
      "orders",
    ]);
  });

  it("sorts numbered names by value, not by digit", () => {
    expect(ids(sortResourcesById(asResources(["shard-10", "shard-2", "shard-1"])))).toEqual([
      "shard-1",
      "shard-2",
      "shard-10",
    ]);
  });

  it("mixes cases into one alphabetical run", () => {
    expect(ids(sortResourcesById(asResources(["Zebra", "apple", "Mango"])))).toEqual([
      "apple",
      "Mango",
      "Zebra",
    ]);
  });

  it("leaves the input array untouched", () => {
    const original = asResources(["b", "a"]);
    const sorted = sortResourcesById(original);

    expect(ids(original)).toEqual(["b", "a"]);
    expect(ids(sorted)).toEqual(["a", "b"]);
  });

  it("handles empty and single-item lists", () => {
    expect(sortResourcesById([])).toEqual([]);
    expect(ids(sortResourcesById(asResources(["only"])))).toEqual(["only"]);
  });
});
