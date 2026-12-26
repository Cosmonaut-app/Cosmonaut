import { describe, expect, it } from "vitest";
import { actionableCount, isHealthy, summaryStats } from "@/lib/loadAdvisor";
import type { LoadFinding, LoadReport, LoadSummary } from "@/lib/types";

function summary(overrides: Partial<LoadSummary> = {}): LoadSummary {
  return {
    sample_count: 10,
    interval_seconds: 300,
    total_request_units: 0,
    peak_ru_per_second: null,
    avg_ru_per_second: null,
    total_requests: 0,
    throttled_requests: 0,
    throttle_rate: null,
    peak_normalized_ru: null,
    avg_normalized_ru: null,
    data_bytes: null,
    index_bytes: null,
    throughput: null,
    provisioned_ru: null,
    operation_mix: [],
    write_share: null,
    ...overrides,
  };
}

function finding(overrides: Partial<LoadFinding> = {}): LoadFinding {
  return {
    code: "throttling",
    severity: "critical",
    title: "throttled",
    detail: "",
    recommendation: "",
    evidence: [],
    action: null,
    ...overrides,
  };
}

function report(findings: LoadFinding[]): LoadReport {
  return {
    timespan: "PT24H",
    interval: "PT1H",
    scope: "orders / items",
    summary: summary(),
    findings,
    degraded: [],
  };
}

describe("summaryStats", () => {
  it("says throttling is unknown rather than zero when the split was unavailable", () => {
    // Reporting "0%" from a missing dimension would read as a clean bill of health.
    const stats = summaryStats(summary({ throttle_rate: null, total_requests: 900 }));

    expect(stats).toContainEqual({ label: "Throttled", value: "unknown" });
  });

  it("reports the throttle rate against the request count when it is known", () => {
    const stats = summaryStats(summary({ throttle_rate: 0.042, total_requests: 1200 }));

    expect(stats).toContainEqual({ label: "Throttled", value: "4.2% of 1,200" });
  });

  it("leaves out numbers the metrics did not supply", () => {
    const labels = summaryStats(summary()).map((stat) => stat.label);

    expect(labels).toEqual(["Throttled"]);
  });

  it("marks an autoscale ceiling as a maximum", () => {
    const stats = summaryStats(
      summary({ provisioned_ru: 4000, throughput: { type: "autoscale", max_rus: 4000 } }),
    );

    expect(stats).toContainEqual({ label: "Provisioned", value: "4,000 RU/s max" });
  });

  it("keeps small rates readable to a decimal", () => {
    const stats = summaryStats(summary({ peak_ru_per_second: 12.34 }));

    expect(stats).toContainEqual({ label: "Peak", value: "12.3 RU/s" });
  });
});

describe("isHealthy", () => {
  it("is true only when nothing at all was reported", () => {
    expect(isHealthy(report([]))).toBe(true);
    // An empty window still carries a finding, so it is never mistaken for health.
    expect(isHealthy(report([finding({ code: "no_data", severity: "info" })]))).toBe(false);
  });
});

describe("actionableCount", () => {
  it("counts only what needs attention", () => {
    const counted = actionableCount(
      report([
        finding({ code: "throttling", severity: "critical" }),
        finding({ code: "index_overhead", severity: "warning" }),
        finding({ code: "ru_trend", severity: "info" }),
      ]),
    );

    expect(counted).toBe(2);
  });
});
