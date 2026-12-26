/**
 * Ordering for the resource lists in the explorer.
 *
 * Cosmos DB returns containers in whatever order the service feels like, which
 * is stable enough to look deliberate and arbitrary enough to be useless — an
 * account with thirty containers becomes a scan. Sorting happens on the client
 * because the REST feed offers no ordering of its own.
 */

/**
 * Case-insensitive, digit-aware collation.
 *
 * `numeric` is what puts "shard-2" before "shard-10"; plain string comparison
 * orders them the other way round, which reads as broken to anyone naming
 * containers with a counter.
 */
const COLLATOR = new Intl.Collator("en", { numeric: true, sensitivity: "base" });

/** Compares two resource ids the way the explorer lists them. */
export function compareResourceIds(a: string, b: string): number {
  const collated = COLLATOR.compare(a, b);
  // Ties happen when two ids differ only by case, which Cosmos DB allows. Falling
  // back to a raw comparison keeps the order stable instead of dependent on the
  // order the service happened to return them in.
  return collated !== 0 ? collated : a < b ? -1 : a > b ? 1 : 0;
}

/** Returns a new array of resources ordered by id. */
export function sortResourcesById<T extends { id: string }>(resources: readonly T[]): T[] {
  return [...resources].sort((a, b) => compareResourceIds(a.id, b.id));
}
