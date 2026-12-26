/**
 * Throughput provisioning rules and cost math.
 *
 * Kept out of the React layer so the limits Cosmos DB enforces server-side can be
 * asserted directly: a rejected create is a round-trip and an error toast, while a
 * check here fails the field before the dialog submits.
 *
 * Prices are the standard single-region rates Cosmos DB bills per RU/s-hour. They
 * are estimates shown next to the input, not a billing source of truth — a discount,
 * a second region, or reserved capacity all move the real number.
 */

import type { ThroughputConfig } from "@/lib/types";

/** Cosmos DB bills provisioned throughput per hour; a month is normalized to 730 hours. */
export const HOURS_PER_MONTH = 730;
export const HOURS_PER_DAY = 24;

/** USD per RU/s per hour for manually provisioned throughput. */
export const MANUAL_RATE_PER_RU_HOUR = 0.00008;
/** USD per max RU/s per hour for autoscale, which carries a premium over manual. */
export const AUTOSCALE_RATE_PER_RU_HOUR = 0.00012;

export const MANUAL_MIN_RUS = 400;
export const MANUAL_MAX_RUS = 1_000_000;
export const MANUAL_STEP_RUS = 100;

export const AUTOSCALE_MIN_MAX_RUS = 1_000;
export const AUTOSCALE_MAX_MAX_RUS = 1_000_000;
export const AUTOSCALE_STEP_RUS = 1_000;
/** Autoscale scales down to a tenth of the configured maximum, never below. */
export const AUTOSCALE_MIN_FACTOR = 10;

/** Azure's public RU/s sizing tool, linked from the throughput fields. */
export const CAPACITY_CALCULATOR_URL = "https://cosmos.azure.com/capacitycalculator/";

export type ThroughputMode = "autoscale" | "manual";

/** A throughput choice as the form holds it: both modes keep their own last value. */
export interface ThroughputSelection {
  mode: ThroughputMode;
  /** Maximum RU/s when the mode is autoscale. */
  autoscaleMaxRus: number;
  /** Provisioned RU/s when the mode is manual. */
  manualRus: number;
}

export const DEFAULT_THROUGHPUT_SELECTION: ThroughputSelection = {
  mode: "autoscale",
  autoscaleMaxRus: 4_000,
  manualRus: 400,
};

/** The floor autoscale will scale down to for a given maximum. */
export function autoscaleMinRus(maxRus: number): number {
  return Math.round(maxRus / AUTOSCALE_MIN_FACTOR);
}

function formatRus(rus: number): string {
  return rus.toLocaleString("en-US");
}

/**
 * Validates one throughput value, returning a message or `null` when it is usable.
 *
 * Non-integers are rejected up front: an empty number input reads as `NaN`, and
 * without this it would sail past the range checks and be sent as `null`.
 */
export function validateThroughput(selection: ThroughputSelection): string | null {
  if (selection.mode === "manual") {
    const { manualRus } = selection;
    if (!Number.isInteger(manualRus)) return "Required RU/s must be a whole number";
    if (manualRus < MANUAL_MIN_RUS)
      return `Required RU/s must be at least ${formatRus(MANUAL_MIN_RUS)}`;
    if (manualRus > MANUAL_MAX_RUS)
      return `Required RU/s cannot exceed ${formatRus(MANUAL_MAX_RUS)}. Request a quota increase for more.`;
    if (manualRus % MANUAL_STEP_RUS !== 0)
      return `Required RU/s must be a multiple of ${MANUAL_STEP_RUS}`;
    return null;
  }

  const { autoscaleMaxRus } = selection;
  if (!Number.isInteger(autoscaleMaxRus)) return "Maximum RU/s must be a whole number";
  if (autoscaleMaxRus < AUTOSCALE_MIN_MAX_RUS)
    return `Maximum RU/s must be at least ${formatRus(AUTOSCALE_MIN_MAX_RUS)}`;
  if (autoscaleMaxRus > AUTOSCALE_MAX_MAX_RUS)
    return `Maximum RU/s cannot exceed ${formatRus(AUTOSCALE_MAX_MAX_RUS)}. Request a quota increase for more.`;
  if (autoscaleMaxRus % AUTOSCALE_STEP_RUS !== 0)
    return `Maximum RU/s must be a multiple of ${formatRus(AUTOSCALE_STEP_RUS)}`;
  return null;
}

/**
 * Reads an existing offer back into the form's shape.
 *
 * Lets a provisioned database be described with exactly the same range and cost
 * wording the create dialog showed when it was provisioned; the mode that is not
 * in use keeps its default so the value is still a complete selection.
 */
export function selectionFromConfig(config: ThroughputConfig): ThroughputSelection {
  return config.type === "manual"
    ? { ...DEFAULT_THROUGHPUT_SELECTION, mode: "manual", manualRus: config.rus }
    : { ...DEFAULT_THROUGHPUT_SELECTION, mode: "autoscale", autoscaleMaxRus: config.max_rus };
}

/**
 * The RU/s a throughput offer covers, as a range for autoscale.
 *
 * Autoscale is the case worth spelling out: "Autoscale 4,000 RU/s" hides that the
 * account is also billed for a 400 RU/s floor.
 */
export function throughputRangeLabel(config: ThroughputConfig): string {
  if (config.type === "manual") return `${formatRus(config.rus)} RU/s`;
  return `${formatRus(autoscaleMinRus(config.max_rus))} - ${formatRus(config.max_rus)} RU/s`;
}

/** Maps a form selection onto the wire shape the backend expects. */
export function toThroughputConfig(selection: ThroughputSelection): ThroughputConfig {
  return selection.mode === "manual"
    ? { type: "manual", rus: selection.manualRus }
    : { type: "autoscale", max_rus: selection.autoscaleMaxRus };
}

/**
 * Formats a USD amount, keeping cent precision but extending far enough to stay
 * meaningful for small numbers.
 *
 * Fixed two decimals would render an hourly rate of $0.032 as "$0.03" and a per-RU
 * price of $0.00008 as "$0.00", so the fraction width grows until at least two
 * significant digits survive. Trailing zeros are trimmed above two decimals.
 */
export function formatUsd(amount: number): string {
  if (!Number.isFinite(amount)) return "—";
  const magnitude = Math.abs(amount);
  const maximumFractionDigits =
    magnitude === 0 ? 2 : Math.max(2, Math.min(6, -Math.floor(Math.log10(magnitude)) + 1));
  return `$${amount.toLocaleString("en-US", {
    minimumFractionDigits: 2,
    maximumFractionDigits,
  })}`;
}

export interface ManualCostEstimate {
  hourly: number;
  daily: number;
  monthly: number;
}

export function manualCostEstimate(rus: number, regions = 1): ManualCostEstimate {
  const hourly = rus * MANUAL_RATE_PER_RU_HOUR * regions;
  return { hourly, daily: hourly * HOURS_PER_DAY, monthly: hourly * HOURS_PER_MONTH };
}

export interface AutoscaleCostEstimate {
  minRus: number;
  maxRus: number;
  minMonthly: number;
  maxMonthly: number;
}

export function autoscaleCostEstimate(maxRus: number, regions = 1): AutoscaleCostEstimate {
  const minRus = autoscaleMinRus(maxRus);
  const rate = AUTOSCALE_RATE_PER_RU_HOUR * HOURS_PER_MONTH * regions;
  return {
    minRus,
    maxRus,
    minMonthly: minRus * rate,
    maxMonthly: maxRus * rate,
  };
}

/**
 * The one-line estimate rendered under the RU/s field.
 *
 * Autoscale is billed on whatever it scaled to during the hour, so it can only be
 * quoted as a range; manual is a flat rate and is quoted per hour, day and month.
 * Returns `null` when the value is invalid — an estimate off a rejected number is
 * noise stacked on top of the validation message.
 */
export function throughputCostSummary(selection: ThroughputSelection, regions = 1): string | null {
  if (validateThroughput(selection)) return null;

  if (selection.mode === "manual") {
    const { hourly, daily, monthly } = manualCostEstimate(selection.manualRus, regions);
    return (
      `Estimated cost (USD): ${formatUsd(hourly)} hourly / ${formatUsd(daily)} daily / ` +
      `${formatUsd(monthly)} monthly (${regions} region, ${formatRus(selection.manualRus)} RU/s, ` +
      `${formatUsd(MANUAL_RATE_PER_RU_HOUR)}/RU)`
    );
  }

  const { minRus, maxRus, minMonthly, maxMonthly } = autoscaleCostEstimate(
    selection.autoscaleMaxRus,
    regions,
  );
  return (
    `Estimated monthly cost (USD): ${formatUsd(minMonthly)} - ${formatUsd(maxMonthly)} ` +
    `(${regions} region, ${formatRus(minRus)} - ${formatRus(maxRus)} RU/s, ` +
    `${formatUsd(AUTOSCALE_RATE_PER_RU_HOUR)}/RU)`
  );
}
