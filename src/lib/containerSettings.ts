/**
 * Container settings rules, kept out of the React layer so the encodings Cosmos DB
 * uses can be asserted directly.
 *
 * The awkward one is time to live: the service expresses three states in a single
 * nullable number — absent is off, -1 is on with no default expiry, and a positive
 * number is the default expiry in seconds. The dialog shows three choices, so the
 * mapping between the two lives here rather than being re-derived per component.
 */

import type { ContainerSettings, GeospatialType } from "@/lib/types";

export type TtlMode = "off" | "on_no_default" | "on";

/** The `defaultTtl` value that means "on, but documents do not expire by default". */
export const TTL_ON_NO_DEFAULT = -1;
export const MIN_TTL_SECONDS = 1;
/** Cosmos DB stores the TTL as a 32-bit signed integer. */
export const MAX_TTL_SECONDS = 2_147_483_647;

/** The TTL choice as the form holds it: the seconds survive toggling the mode. */
export interface TtlSelection {
  mode: TtlMode;
  seconds: number;
}

export const DEFAULT_TTL_SELECTION: TtlSelection = { mode: "off", seconds: 3600 };

/** Reads a stored `default_ttl` into the three-way choice the dialog shows. */
export function ttlSelectionFromSettings(defaultTtl: number | null | undefined): TtlSelection {
  if (defaultTtl === null || defaultTtl === undefined) return DEFAULT_TTL_SELECTION;
  if (defaultTtl === TTL_ON_NO_DEFAULT) {
    return { ...DEFAULT_TTL_SELECTION, mode: "on_no_default" };
  }
  return { mode: "on", seconds: defaultTtl };
}

/** Maps the choice back onto the value Cosmos DB stores. */
export function ttlToDefaultTtl(selection: TtlSelection): number | null {
  if (selection.mode === "off") return null;
  if (selection.mode === "on_no_default") return TTL_ON_NO_DEFAULT;
  return selection.seconds;
}

/** Validates the seconds field, which only matters in the "on" mode. */
export function validateTtl(selection: TtlSelection): string | null {
  if (selection.mode !== "on") return null;
  const { seconds } = selection;
  // A cleared number input reads as NaN; without this it would be sent as null and
  // silently turn the TTL off instead of reporting the empty field.
  if (!Number.isInteger(seconds)) return "Time to live must be a whole number of seconds";
  if (seconds < MIN_TTL_SECONDS) return `Time to live must be at least ${MIN_TTL_SECONDS} second`;
  if (seconds > MAX_TTL_SECONDS)
    return `Time to live cannot exceed ${MAX_TTL_SECONDS.toLocaleString("en-US")} seconds`;
  return null;
}

/** One-line description of a stored TTL, for read-only summaries. */
export function describeTtl(defaultTtl: number | null | undefined): string {
  const selection = ttlSelectionFromSettings(defaultTtl);
  if (selection.mode === "off") return "Off";
  if (selection.mode === "on_no_default") return "On (no default)";
  return `${selection.seconds.toLocaleString("en-US")} seconds`;
}

/**
 * Whether the container is partitioned across more than one level.
 *
 * Reads the paths rather than the `kind`, because `kind` is missing on containers
 * created before hierarchical partition keys existed while the paths never are.
 */
export function isHierarchicallyPartitioned(settings: { partition_key_paths: string[] }): boolean {
  return settings.partition_key_paths.length > 1;
}

/** The note shown under the partition key, mirroring the Azure portal's wording. */
export function partitionKeySummary(settings: { partition_key_paths: string[] }): string {
  const levels = settings.partition_key_paths.length;
  if (levels === 0) return "No partition key metadata.";
  if (levels === 1) return "Non-hierarchically partitioned container.";
  return `Hierarchically partitioned container (${levels} levels).`;
}

/** True when the form differs from what is stored, so Save can stay disabled. */
export function hasSettingsChanges(
  settings: ContainerSettings,
  ttl: TtlSelection,
  geospatialType: GeospatialType,
): boolean {
  const storedTtl = settings.default_ttl ?? null;
  return ttlToDefaultTtl(ttl) !== storedTtl || geospatialType !== settings.geospatial_type;
}
