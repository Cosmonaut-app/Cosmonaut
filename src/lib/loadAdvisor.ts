import type { LoadAction, LoadReport, LoadSeverity, LoadSummary } from "@/lib/types";

/** How a severity is announced, so the same words appear in the badge and in tests. */
export const SEVERITY_LABEL: Record<LoadSeverity, string> = {
  critical: "Critical",
  warning: "Warning",
  info: "Info",
};

/**
 * Where a finding is resolved.
 *
 * Only the actions the app can actually open are listed; a finding whose action
 * has no entry here renders as advice with no button, which is honest about the
 * fact that Cosmos DB has no in-place editor for it.
 */
export const ACTION_LABEL: Partial<Record<LoadAction, string>> = {
  indexing_policy: "Open indexing policy",
  partition_key: "Recreate container",
};

/** The window the advisor reads, and the bucket size Azure Monitor returns. */
export const ADVISOR_RANGES = {
  PT1H: { label: "1 hour", interval: "PT5M" },
  PT6H: { label: "6 hours", interval: "PT5M" },
  PT24H: { label: "24 hours", interval: "PT1H" },
  P7D: { label: "7 days", interval: "PT1H" },
} as const;

export type AdvisorRange = keyof typeof ADVISOR_RANGES;

export function formatRu(value: number): string {
  if (value >= 100) return `${Math.round(value).toLocaleString()} RU/s`;
  return `${value.toFixed(1)} RU/s`;
}

export function formatPercent(fraction: number): string {
  return `${(fraction * 100).toFixed(1)}%`;
}

/**
 * A headline row for the report, skipping anything the metrics did not supply.
 *
 * A missing number is left out rather than shown as a zero: "0 throttled" and
 * "throttling unknown" lead to opposite decisions.
 */
export function summaryStats(summary: LoadSummary): Array<{ label: string; value: string }> {
  const stats: Array<{ label: string; value: string }> = [];

  if (summary.peak_ru_per_second != null) {
    stats.push({ label: "Peak", value: formatRu(summary.peak_ru_per_second) });
  }
  if (summary.avg_ru_per_second != null) {
    stats.push({ label: "Average", value: formatRu(summary.avg_ru_per_second) });
  }
  if (summary.provisioned_ru != null) {
    const provisioned =
      summary.throughput?.type === "autoscale"
        ? `${formatRu(summary.provisioned_ru)} max`
        : formatRu(summary.provisioned_ru);
    stats.push({ label: "Provisioned", value: provisioned });
  }
  if (summary.peak_normalized_ru != null) {
    stats.push({
      label: "Hottest partition",
      value: `${Math.round(summary.peak_normalized_ru)}%`,
    });
  }
  stats.push({
    label: "Throttled",
    value:
      summary.throttle_rate == null
        ? "unknown"
        : `${formatPercent(summary.throttle_rate)} of ${Math.round(
            summary.total_requests,
          ).toLocaleString()}`,
  });
  if (summary.write_share != null) {
    stats.push({ label: "Writes", value: formatPercent(summary.write_share) });
  }

  return stats;
}

/**
 * Whether the report found nothing wrong, as opposed to finding nothing at all.
 *
 * A window with no datapoints always carries the `no_data` finding, so an empty
 * findings list here really does mean the workload looked healthy.
 */
export function isHealthy(report: LoadReport): boolean {
  return report.findings.length === 0;
}

/** Findings that need attention, for the count on the tab. */
export function actionableCount(report: LoadReport): number {
  return report.findings.filter((finding) => finding.severity !== "info").length;
}
