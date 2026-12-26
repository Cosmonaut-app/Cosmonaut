import { describe, expect, it } from "vitest";
import { formatBytes, formatDuration, formatWhen } from "./format";

describe("formatBytes", () => {
  it("shows whole bytes below 1 KiB", () => {
    expect(formatBytes(0)).toBe("0 B");
    expect(formatBytes(512)).toBe("512 B");
    expect(formatBytes(1023)).toBe("1023 B");
  });

  it("steps up through binary units", () => {
    expect(formatBytes(1024)).toBe("1.0 KB");
    expect(formatBytes(1536)).toBe("1.5 KB");
    expect(formatBytes(1024 ** 2)).toBe("1.0 MB");
    expect(formatBytes(1024 ** 3)).toBe("1.0 GB");
    expect(formatBytes(1024 ** 4)).toBe("1.0 TB");
  });

  it("clamps beyond the largest known unit instead of emitting undefined", () => {
    expect(formatBytes(1024 ** 6)).toMatch(/TB$/);
  });

  it("handles negative and non-finite input", () => {
    expect(formatBytes(-1536)).toBe("-1.5 KB");
    expect(formatBytes(Number.NaN)).toBe("—");
    expect(formatBytes(Number.POSITIVE_INFINITY)).toBe("—");
  });
});

describe("formatDuration", () => {
  it("shows milliseconds below a second", () => {
    expect(formatDuration(0)).toBe("0ms");
    expect(formatDuration(999)).toBe("999ms");
  });

  it("shows seconds below a minute", () => {
    expect(formatDuration(1000)).toBe("1.0s");
    expect(formatDuration(59_900)).toBe("59.9s");
  });

  it("shows minutes at and beyond a minute", () => {
    expect(formatDuration(60_000)).toBe("1.0m");
    expect(formatDuration(150_000)).toBe("2.5m");
  });

  it("handles negative and non-finite input", () => {
    expect(formatDuration(-1500)).toBe("-1.5s");
    expect(formatDuration(Number.NaN)).toBe("—");
  });
});

describe("formatWhen", () => {
  const now = Date.parse("2026-07-18T12:00:00Z");
  const ago = (ms: number) => new Date(now - ms).toISOString();

  it("collapses anything under a minute to 'just now'", () => {
    expect(formatWhen(ago(0), now)).toBe("just now");
    expect(formatWhen(ago(59_000), now)).toBe("just now");
  });

  it("reports minutes, hours, then days", () => {
    expect(formatWhen(ago(60_000), now)).toBe("1m ago");
    expect(formatWhen(ago(45 * 60_000), now)).toBe("45m ago");
    expect(formatWhen(ago(3_600_000), now)).toBe("1h ago");
    expect(formatWhen(ago(5 * 3_600_000), now)).toBe("5h ago");
    expect(formatWhen(ago(86_400_000), now)).toBe("1d ago");
    expect(formatWhen(ago(9 * 86_400_000), now)).toBe("9d ago");
  });

  it("treats a future timestamp as 'just now' rather than negative", () => {
    // Clock skew between the machine and Cosmos DB should not render "-1m ago".
    expect(formatWhen(new Date(now + 60_000).toISOString(), now)).toBe("just now");
  });

  it("returns a placeholder for an unparseable timestamp", () => {
    // The previous inline implementation produced "NaNd ago" here.
    expect(formatWhen("not-a-date", now)).toBe("—");
    expect(formatWhen("", now)).toBe("—");
  });
});
