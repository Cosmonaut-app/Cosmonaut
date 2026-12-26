/// <reference types="node" />
import { readdirSync, readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The cosmic palette is the product brand. After the native-macOS pass it is
 * confined to data surfaces — charts, cost badges, status dots, the brand orb.
 * Chrome uses the system accent so the app matches whatever the user picked in
 * System Settings.
 *
 * Files listed here are data surfaces and may use `cosmic-*`, but only up to
 * an exact per-file budget: the number of `cosmic-` substring occurrences
 * (not lines — a single line can carry more than one occurrence) that file is
 * allowed to contain right now.
 *
 * A budget must only ever be LOWERED, never raised, without a deliberate
 * decision. Raising it "to make the test pass" reopens exactly the hole this
 * test exists to close: a file allowlisted for one legitimate usage would
 * again grant blanket permission for any new cosmic usage added to it — which
 * is how two cosmic-branded buttons previously slipped past a Set-based
 * version of this same test. When a usage is removed, lower the matching
 * budget — a budget that is now higher than the actual count is stale and
 * fails the second test below. When a file graduates to fully native styling,
 * delete its entry entirely.
 */
const DATA_SURFACES = new Map<string, number>([
  ["components/layout/StatusBar.tsx", 9],
  ["components/results/ResultsPanel.tsx", 7],
  ["components/results/ResultsTable.tsx", 8],
  ["components/results/ExplainPlanPanel.tsx", 7],
  ["components/results/IndexAdvisorPanel.tsx", 3],
  ["components/results/InsightsDashboardPanel.tsx", 1],
  ["components/dialogs/UsageMetricsDialog.tsx", 5],
  // The dialog title's icon. The plots themselves use the chart tokens, which
  // is what a data surface should reach for.
  ["components/dialogs/AccountDashboardDialog.tsx", 1],
  ["components/dialogs/DatabaseConfigurationDialog.tsx", 8],
  ["components/dialogs/ContainerActionsDialog.tsx", 5],
  ["components/dialogs/ContainerActionMenu.tsx", 2],
  ["components/dialogs/ImportOutcome.tsx", 1],
  ["components/connection/ConnectionList.tsx", 1],
  ["components/editor/QueryToolbar.tsx", 9],
  ["components/editor/SaveQueryPopover.tsx", 2],
  // The AI assistant's mark: the orb avatar, the send button, the panel's top
  // hairline, the composer's focus ring and the trigger's sparkle. They tell
  // the generated query apart from the user's own; the rest of the popover
  // (chips, buttons, request bubble) uses the system accent.
  ["components/editor/AiQueryPopover.tsx", 5],
  ["components/explorer/DatabaseTree.tsx", 4],
  // The Run button and ResizeHandle were de-branded to the system accent;
  // the remaining usages are the RU-cost badges and the empty-state icons.
  ["components/layout/MainPanel.tsx", 6],
  // Allowlisted solely for the connection-status dots in ConnectionSwitcher
  // (bg-cosmic-success), which are a permitted status-dot data surface. Every
  // chrome usage in this file (resize handle, connection-switcher hover
  // border) was already de-branded in Task 8 — this is not blanket
  // permission for the rest of the file.
  ["components/layout/AppLayout.tsx", 3],
]);

const SRC = path.resolve(__dirname, "..");

function walk(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return walk(full);
    if (!/\.tsx?$/.test(entry.name) || /\.test\.tsx?$/.test(entry.name)) return [];
    return [full];
  });
}

function countCosmicUsages(contents: string): number {
  return (contents.match(/cosmic-/g) ?? []).length;
}

describe("brand boundary", () => {
  it("keeps cosmic-* out of chrome components and within each data surface's budget", () => {
    const offenders = walk(path.join(SRC, "components")).flatMap((file) => {
      const rel = path.relative(SRC, file).split(path.sep).join("/");
      const count = countCosmicUsages(readFileSync(file, "utf8"));
      if (count === 0) return [];

      const budget = DATA_SURFACES.get(rel);
      if (budget === undefined) {
        return [
          `${rel}: ${count} cosmic- usage(s) found but file is not an allowlisted data surface`,
        ];
      }
      if (count > budget) {
        return [`${rel}: ${count} cosmic- usage(s) exceeds its budget of ${budget}`];
      }
      return [];
    });

    expect(offenders).toEqual([]);
  });

  it("has no stale allowlist entries (budget higher than actual usage)", () => {
    const stale = [...DATA_SURFACES.entries()].flatMap(([rel, budget]) => {
      const count = countCosmicUsages(readFileSync(path.join(SRC, rel), "utf8"));
      if (count < budget) {
        return [`${rel}: budget is ${budget} but only ${count} usage(s) remain — lower the budget`];
      }
      return [];
    });

    expect(stale).toEqual([]);
  });
});
