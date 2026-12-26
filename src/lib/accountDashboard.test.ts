import { describe, expect, it } from "vitest";
import {
  bucketCount,
  formatValue,
  headlineLabel,
  panelScale,
  polylinePoints,
  seriesColor,
} from "@/lib/accountDashboard";
import type { DashboardPanel, DashboardSeries } from "@/lib/types";

function series(label: string, values: number[]): DashboardSeries {
  const points = values.map((value, index) => ({
    timestamp: `2026-07-30T${String(10 + index).padStart(2, "0")}:00:00Z`,
    value,
  }));
  return {
    label,
    points,
    headline: values.length > 0 ? values[values.length - 1] : 0,
    peak: values.length > 0 ? Math.max(...values) : 0,
    total: values.reduce((sum, value) => sum + value, 0),
  };
}

function panel(overrides: Partial<DashboardPanel> = {}): DashboardPanel {
  return {
    id: "requests",
    title: "Total Requests",
    subtitle: "",
    unit: "count",
    aggregation: "total",
    interval: "PT1H",
    series: [series("200", [10, 20])],
    series_truncated: 0,
    ...overrides,
  };
}

describe("formatValue", () => {
  it("scales bytes in binary units", () => {
    expect(formatValue(317.8762 * 1024 ** 2, "bytes")).toBe("318 MiB");
    expect(formatValue(5.9178 * 1024 ** 2, "bytes")).toBe("5.9 MiB");
    expect(formatValue(512, "bytes")).toBe("512 B");
  });

  it("keeps a decimal only where it carries information", () => {
    expect(formatValue(100, "percent")).toBe("100%");
    expect(formatValue(2.5, "percent")).toBe("2.5%");
    expect(formatValue(11.821, "milliseconds")).toBe("11.8 ms");
    expect(formatValue(2.2167, "milliseconds")).toBe("2.22 ms");
  });

  it("groups counts", () => {
    expect(formatValue(7808, "count")).toBe("7,808");
  });
});

describe("panelScale", () => {
  it("pins percentages to a full scale of 100", () => {
    // A collection at 30% must not fill the plot just because it is the busiest
    // one on screen — the whole point of the panel is how close to 100 it is.
    const scale = panelScale(panel({ unit: "percent", series: [series("items", [12, 30])] }));

    expect(scale.max).toBe(100);
  });

  it("lets a percentage above 100 set its own scale", () => {
    const scale = panelScale(panel({ unit: "percent", series: [series("items", [140])] }));

    expect(scale.max).toBe(140);
  });

  it("shares one scale across the panel's series", () => {
    const scale = panelScale(
      panel({ series: [series("200", [10]), series("429", [400])], unit: "count" }),
    );

    expect(scale.max).toBe(400);
  });

  it("never divides by zero on an all-zero panel", () => {
    expect(panelScale(panel({ series: [series("200", [0, 0])] })).max).toBe(1);
  });
});

describe("polylinePoints", () => {
  it("places buckets by index across the shared axis", () => {
    const points = polylinePoints(series("200", [0, 50, 100]), 100, 100, 10, 3);

    expect(points).toBe("0.0,10.0 50.0,5.0 100.0,0.0");
  });

  it("keeps a short series on the shared grid rather than stretching it", () => {
    // Two buckets out of a five-bucket window occupy the first half of the plot.
    const points = polylinePoints(series("200", [100, 100]), 100, 100, 10, 5);

    expect(points).toBe("0.0,0.0 25.0,0.0");
  });

  it("clamps a value above the scale to the top of the plot", () => {
    expect(polylinePoints(series("200", [200]), 100, 100, 10, 1)).toBe("0.0,0.0");
  });

  it("has nothing to draw for an empty series", () => {
    expect(polylinePoints(series("200", []), 100, 100, 10, 1)).toBe("");
  });
});

describe("panel metadata", () => {
  it("names what the legend number means", () => {
    expect(headlineLabel(panel({ aggregation: "total" }))).toBe("sum");
    expect(headlineLabel(panel({ aggregation: "maximum" }))).toBe("max");
    expect(headlineLabel(panel({ aggregation: "average" }))).toBe("latest");
  });

  it("takes the widest series as the bucket count", () => {
    expect(bucketCount(panel({ series: [series("a", [1]), series("b", [1, 2, 3])] }))).toBe(3);
  });

  it("cycles the plot colours", () => {
    expect(seriesColor(0)).toBe(seriesColor(5));
    expect(seriesColor(0)).not.toBe(seriesColor(1));
  });
});
