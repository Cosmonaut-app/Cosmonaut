import type { DashboardPanel, DashboardSeries, DashboardUnit } from "@/lib/types";

/** The windows the dashboard offers, and the bucket each one reads. */
export const DASHBOARD_RANGES = {
  PT1H: { label: "1 hour", interval: "PT5M" },
  PT6H: { label: "6 hours", interval: "PT5M" },
  PT24H: { label: "24 hours", interval: "PT1H" },
  P7D: { label: "7 days", interval: "PT1H" },
} as const;

export type DashboardRange = keyof typeof DASHBOARD_RANGES;

/** Plot colours, cycled per series. Kept to the chart tokens so both appearances hold. */
export const SERIES_COLORS = [
  "var(--chart-1)",
  "var(--chart-2)",
  "var(--chart-3)",
  "var(--chart-4)",
  "var(--chart-5)",
] as const;

export function seriesColor(index: number): string {
  return SERIES_COLORS[index % SERIES_COLORS.length];
}

export function formatValue(value: number, unit: DashboardUnit): string {
  if (unit === "bytes") return formatBytes(value);
  if (unit === "percent") return `${round(value, value < 10 ? 1 : 0)}%`;
  if (unit === "milliseconds") return `${round(value, value < 10 ? 2 : 1)} ms`;
  return Math.round(value).toLocaleString();
}

function round(value: number, digits: number): string {
  return value.toFixed(digits).replace(/\.0+$/, "");
}

function formatBytes(value: number): string {
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let scaled = value;
  let unit = 0;
  while (scaled >= 1024 && unit < units.length - 1) {
    scaled /= 1024;
    unit += 1;
  }
  return `${unit === 0 ? Math.round(scaled) : scaled.toFixed(scaled >= 100 ? 0 : 1)} ${units[unit]}`;
}

/** What the legend's number means for this panel, so the column can be labelled. */
export function headlineLabel(panel: DashboardPanel): string {
  if (panel.aggregation === "total") return "sum";
  if (panel.aggregation === "maximum") return "max";
  return "latest";
}

/**
 * The axis every series in a panel is drawn against.
 *
 * One scale per panel rather than per series: series drawn on their own scales
 * look the same height whatever their values, which is exactly the comparison
 * the panel exists to make. Percentages are pinned to 100 so a collection at 30%
 * does not fill the plot just because it is the busiest one on screen.
 */
export function panelScale(panel: DashboardPanel): { max: number } {
  const peak = panel.series.reduce((highest, series) => Math.max(highest, series.peak), 0);
  if (panel.unit === "percent") return { max: Math.max(100, peak) };
  return { max: peak > 0 ? peak : 1 };
}

/**
 * The series as an SVG polyline over a `width` x `height` box.
 *
 * Buckets are placed by index, not by timestamp: Azure Monitor returns a
 * regular grid, and a series that starts late would otherwise be stretched
 * across the whole plot.
 */
export function polylinePoints(
  series: DashboardSeries,
  max: number,
  width: number,
  height: number,
  bucketCount: number,
): string {
  if (series.points.length === 0) return "";
  const lastIndex = Math.max(1, bucketCount - 1);

  return series.points
    .map((point, index) => {
      const x = (index / lastIndex) * width;
      const y = height - (max > 0 ? Math.min(point.value / max, 1) : 0) * height;
      return `${x.toFixed(1)},${y.toFixed(1)}`;
    })
    .join(" ");
}

/** The widest bucket count in the panel, which sets the shared x axis. */
export function bucketCount(panel: DashboardPanel): number {
  return panel.series.reduce((widest, series) => Math.max(widest, series.points.length), 0);
}

/** Start and end of the window covered, for the axis labels. */
export function timeExtent(panel: DashboardPanel): { start: string; end: string } | null {
  const stamps = panel.series
    .flatMap((series) => series.points.map((point) => point.timestamp))
    .sort();
  if (stamps.length === 0) return null;

  return { start: formatClock(stamps[0]), end: formatClock(stamps[stamps.length - 1]) };
}

function formatClock(iso: string): string {
  const at = new Date(iso);
  if (Number.isNaN(at.getTime())) return iso;
  return at.toLocaleString(undefined, { month: "short", day: "numeric", hour: "numeric" });
}
