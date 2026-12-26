/**
 * Shared display formatters.
 *
 * These previously lived as private copies inside components, which let the same
 * value render inconsistently — `formatBytes` existed twice with different unit
 * ceilings and precision, so one panel showed "1.50 KB" where another showed
 * "1.5 KB" for the same number. One implementation here keeps them in step.
 */

const BYTE_UNITS = ["B", "KB", "MB", "GB", "TB"] as const;

/**
 * Formats a byte count using binary units, one decimal place above bytes.
 *
 * Whole bytes are shown without a fraction ("512 B") since a partial byte is
 * meaningless. Values beyond the largest known unit clamp to TB rather than
 * producing "undefined".
 */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes)) return "—";
  if (bytes < 0) return `-${formatBytes(-bytes)}`;
  if (bytes < 1024) return `${Math.round(bytes)} B`;

  const exponent = Math.min(Math.floor(Math.log(bytes) / Math.log(1024)), BYTE_UNITS.length - 1);
  const value = bytes / 1024 ** exponent;
  return `${value.toFixed(1)} ${BYTE_UNITS[exponent]}`;
}

/** Formats a millisecond duration, stepping up to seconds and minutes as it grows. */
export function formatDuration(ms: number): string {
  if (!Number.isFinite(ms)) return "—";
  if (ms < 0) return `-${formatDuration(-ms)}`;
  if (ms < 1000) return `${Math.round(ms)}ms`;
  if (ms < 60_000) return `${(ms / 1000).toFixed(1)}s`;
  return `${(ms / 60_000).toFixed(1)}m`;
}

const MINUTE_MS = 60_000;
const HOUR_MS = 3_600_000;
const DAY_MS = 86_400_000;

/**
 * Formats an ISO timestamp as a coarse "time ago" label.
 *
 * Returns "—" for unparseable input rather than "NaNd ago", which is what the
 * previous inline implementation produced for a malformed timestamp.
 */
export function formatWhen(iso: string, now: number = Date.now()): string {
  const parsed = new Date(iso).getTime();
  if (!Number.isFinite(parsed)) return "—";

  const diffMs = now - parsed;
  if (diffMs < 0) return "just now";
  if (diffMs < MINUTE_MS) return "just now";
  if (diffMs < HOUR_MS) return `${Math.floor(diffMs / MINUTE_MS)}m ago`;
  if (diffMs < DAY_MS) return `${Math.floor(diffMs / HOUR_MS)}h ago`;
  return `${Math.floor(diffMs / DAY_MS)}d ago`;
}
