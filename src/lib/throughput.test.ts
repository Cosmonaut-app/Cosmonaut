import { describe, expect, it } from "vitest";
import {
  AUTOSCALE_MAX_MAX_RUS,
  autoscaleCostEstimate,
  autoscaleMinRus,
  DEFAULT_THROUGHPUT_SELECTION,
  formatUsd,
  MANUAL_MAX_RUS,
  manualCostEstimate,
  type ThroughputSelection,
  throughputCostSummary,
  toThroughputConfig,
  validateThroughput,
} from "./throughput";

function autoscale(autoscaleMaxRus: number): ThroughputSelection {
  return { ...DEFAULT_THROUGHPUT_SELECTION, mode: "autoscale", autoscaleMaxRus };
}

function manual(manualRus: number): ThroughputSelection {
  return { ...DEFAULT_THROUGHPUT_SELECTION, mode: "manual", manualRus };
}

describe("validateThroughput", () => {
  it("accepts values on the allowed grid", () => {
    expect(validateThroughput(manual(400))).toBeNull();
    expect(validateThroughput(manual(1200))).toBeNull();
    expect(validateThroughput(manual(MANUAL_MAX_RUS))).toBeNull();
    expect(validateThroughput(autoscale(1000))).toBeNull();
    expect(validateThroughput(autoscale(4000))).toBeNull();
    expect(validateThroughput(autoscale(AUTOSCALE_MAX_MAX_RUS))).toBeNull();
  });

  it("rejects values below the minimum", () => {
    expect(validateThroughput(manual(399))).toMatch(/at least 400/);
    expect(validateThroughput(autoscale(900))).toMatch(/at least 1,000/);
  });

  it("rejects values above the quota ceiling", () => {
    expect(validateThroughput(manual(MANUAL_MAX_RUS + 100))).toMatch(/cannot exceed/);
    expect(validateThroughput(autoscale(AUTOSCALE_MAX_MAX_RUS + 1000))).toMatch(/cannot exceed/);
  });

  it("rejects values between the allowed steps", () => {
    expect(validateThroughput(manual(450))).toMatch(/multiple of 100/);
    expect(validateThroughput(autoscale(4500))).toMatch(/multiple of 1,000/);
  });

  it("rejects a cleared field rather than treating it as zero", () => {
    expect(validateThroughput(manual(Number.NaN))).toMatch(/whole number/);
    expect(validateThroughput(autoscale(Number.NaN))).toMatch(/whole number/);
    expect(validateThroughput(manual(400.5))).toMatch(/whole number/);
  });

  it("only judges the value belonging to the active mode", () => {
    // The inactive mode keeps its own value so switching back restores it; an
    // invalid leftover there must not block a submit.
    expect(validateThroughput({ mode: "manual", manualRus: 400, autoscaleMaxRus: 7 })).toBeNull();
    expect(
      validateThroughput({ mode: "autoscale", autoscaleMaxRus: 4000, manualRus: 1 }),
    ).toBeNull();
  });
});

describe("toThroughputConfig", () => {
  it("maps each mode to its wire shape", () => {
    expect(toThroughputConfig(manual(800))).toEqual({ type: "manual", rus: 800 });
    expect(toThroughputConfig(autoscale(4000))).toEqual({ type: "autoscale", max_rus: 4000 });
  });
});

describe("autoscaleMinRus", () => {
  it("is a tenth of the maximum", () => {
    expect(autoscaleMinRus(4000)).toBe(400);
    expect(autoscaleMinRus(1000)).toBe(100);
  });
});

describe("cost estimates", () => {
  it("prices manual throughput hourly, daily and monthly", () => {
    const { hourly, daily, monthly } = manualCostEstimate(400);
    expect(hourly).toBeCloseTo(0.032, 6);
    expect(daily).toBeCloseTo(0.768, 6);
    expect(monthly).toBeCloseTo(23.36, 6);
  });

  it("prices autoscale as a range between its floor and its maximum", () => {
    const estimate = autoscaleCostEstimate(4000);
    expect(estimate.minRus).toBe(400);
    expect(estimate.minMonthly).toBeCloseTo(35.04, 6);
    expect(estimate.maxMonthly).toBeCloseTo(350.4, 6);
  });

  it("scales with the region count", () => {
    expect(manualCostEstimate(400, 2).monthly).toBeCloseTo(46.72, 6);
    expect(autoscaleCostEstimate(4000, 2).maxMonthly).toBeCloseTo(700.8, 6);
  });
});

describe("formatUsd", () => {
  it("keeps cent precision for ordinary amounts", () => {
    expect(formatUsd(23.36)).toBe("$23.36");
    expect(formatUsd(350.4)).toBe("$350.40");
    expect(formatUsd(0.768)).toBe("$0.77");
  });

  it("widens the fraction so small amounts do not collapse to $0.00", () => {
    expect(formatUsd(0.032)).toBe("$0.032");
    expect(formatUsd(0.00008)).toBe("$0.00008");
    expect(formatUsd(0.00012)).toBe("$0.00012");
  });

  it("renders a free tier as $0.00 rather than a widened zero", () => {
    expect(formatUsd(0)).toBe("$0.00");
  });

  it("renders non-numbers as a dash", () => {
    expect(formatUsd(Number.NaN)).toBe("—");
  });
});

describe("throughputCostSummary", () => {
  it("quotes autoscale as a monthly range", () => {
    expect(throughputCostSummary(autoscale(4000))).toBe(
      "Estimated monthly cost (USD): $35.04 - $350.40 (1 region, 400 - 4,000 RU/s, $0.00012/RU)",
    );
  });

  it("quotes manual per hour, day and month", () => {
    expect(throughputCostSummary(manual(400))).toBe(
      "Estimated cost (USD): $0.032 hourly / $0.77 daily / $23.36 monthly (1 region, 400 RU/s, $0.00008/RU)",
    );
  });

  it("returns nothing for an invalid value", () => {
    expect(throughputCostSummary(manual(450))).toBeNull();
    expect(throughputCostSummary(autoscale(Number.NaN))).toBeNull();
  });
});
