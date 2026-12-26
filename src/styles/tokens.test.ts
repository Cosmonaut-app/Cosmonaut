/// <reference types="node" />
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/**
 * Light and dark are two full palettes, not one palette with a few dark
 * overrides. A token defined in `:root` and forgotten in `.dark` silently keeps
 * its light value in dark mode — a mistake that is invisible in a diff and easy
 * to miss on screen when the colour is close enough to work.
 */
const TOKENS = readFileSync(path.resolve(__dirname, "tokens.css"), "utf8");

function block(selector: string): string {
  const start = TOKENS.indexOf(`${selector} {`);
  if (start < 0) throw new Error(`no ${selector} block in tokens.css`);
  const end = TOKENS.indexOf("\n}", start);
  return TOKENS.slice(start, end);
}

function declaredIn(selector: string): Set<string> {
  return new Set([...block(selector).matchAll(/^\s*(--[\w-]+):/gm)].map((match) => match[1]));
}

/**
 * Tokens that are deliberately light-only: metrics and materials, not colours.
 * Control heights do not change with appearance, and the vibrancy material is
 * a macOS platform concern handled further down the file.
 */
const LIGHT_ONLY = new Set([
  "--h-control-sm",
  "--h-control",
  "--h-control-lg",
  "--h-toolbar",
  "--traffic-light-inset",
  "--primary",
  "--primary-foreground",
  "--ring",
  "--chart-1",
  "--chart-2",
  "--chart-3",
  "--chart-4",
  "--chart-5",
]);

describe("design tokens", () => {
  it("gives every colour token a dark counterpart", () => {
    const light = declaredIn(":root");
    const dark = declaredIn(".dark");

    const missing = [...light].filter((token) => !LIGHT_ONLY.has(token) && !dark.has(token));

    expect(missing).toEqual([]);
  });

  it("defines no dark token that light does not have", () => {
    const light = declaredIn(":root");
    const orphans = [...declaredIn(".dark")].filter((token) => !light.has(token));

    expect(orphans).toEqual([]);
  });

  it("keeps the two palettes at different lightnesses", () => {
    // The brand colours are strokes and small labels on opposite backgrounds,
    // so sharing a value between the two appearances means one of them is
    // under-contrast. Catching an accidental copy-paste is the point.
    const lightBrand = block(":root")
      .match(/--cosmic-cyan:\s*([^;]+);/)?.[1]
      .trim();
    const darkBrand = block(".dark")
      .match(/--cosmic-cyan:\s*([^;]+);/)?.[1]
      .trim();

    expect(lightBrand).toBeDefined();
    expect(darkBrand).toBeDefined();
    expect(lightBrand).not.toEqual(darkBrand);
  });
});
