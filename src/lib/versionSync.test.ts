/// <reference types="node" />
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The app's version is declared in three independent places: package.json,
 * src-tauri/tauri.conf.json, and src-tauri/Cargo.toml. Nothing keeps them in
 * sync automatically, and StatusBar.tsx used to hardcode a fourth copy that
 * drifted from all three (see useAppVersion.ts, which now reads the runtime
 * version instead). This test guards against the three source-of-truth files
 * disagreeing with each other.
 */

const ROOT = path.resolve(__dirname, "../..");

function readPackageJsonVersion(): string {
  const raw = readFileSync(path.join(ROOT, "package.json"), "utf8");
  const parsed = JSON.parse(raw) as { version?: string };
  if (!parsed.version) throw new Error("package.json has no version field");
  return parsed.version;
}

function readTauriConfVersion(): string {
  const raw = readFileSync(path.join(ROOT, "src-tauri/tauri.conf.json"), "utf8");
  const parsed = JSON.parse(raw) as { version?: string };
  if (!parsed.version) throw new Error("src-tauri/tauri.conf.json has no version field");
  return parsed.version;
}

/**
 * Cargo.toml has no JSON parser handy and pulling in a TOML dependency just
 * for one field isn't worth it, so this extracts the version with a regex
 * instead. The naive `/version\s*=\s*"([^"]+)"/` would happily match the
 * *first* hit anywhere in the file — which in this file is a dependency's
 * version (e.g. `tauri-build = { version = "2", ... }` on the very next
 * table after `[package]`), not the package's own version.
 *
 * To avoid that, the file is first sliced down to just the `[package]`
 * table: every line from the `[package]` header up to (but not including)
 * the next line that starts a new table (`[...]`), or end of file if
 * `[package]` happens to be the last table. Only within that slice do we
 * look for a `version = "..."` assignment anchored to the start of a line.
 * Inline dependency tables like `tauri = { version = "2", features = [...] }`
 * live under `[dependencies]`, a different table entirely, so they fall
 * outside the slice and can never be mistaken for the package version — no
 * matter how many dependencies the file gains later or in what order the
 * tables appear.
 */
function readCargoTomlVersion(): string {
  const raw = readFileSync(path.join(ROOT, "src-tauri/Cargo.toml"), "utf8");
  const lines = raw.split("\n");

  const packageHeaderIndex = lines.findIndex((line) => line.trim() === "[package]");
  if (packageHeaderIndex === -1) throw new Error("src-tauri/Cargo.toml has no [package] section");

  const packageSectionLines: string[] = [];
  for (let i = packageHeaderIndex + 1; i < lines.length; i++) {
    if (/^\[/.test(lines[i].trim())) break;
    packageSectionLines.push(lines[i]);
  }

  const versionLine = packageSectionLines.find((line) => /^version\s*=\s*"[^"]+"\s*$/.test(line));
  if (!versionLine) {
    throw new Error("src-tauri/Cargo.toml [package] section has no version field");
  }
  const versionMatch = versionLine.match(/^version\s*=\s*"([^"]+)"\s*$/);
  return (versionMatch as RegExpMatchArray)[1];
}

describe("version sync", () => {
  it("agrees across package.json, tauri.conf.json, and Cargo.toml", () => {
    const packageJsonVersion = readPackageJsonVersion();
    const tauriConfVersion = readTauriConfVersion();
    const cargoTomlVersion = readCargoTomlVersion();

    const versions = new Set([packageJsonVersion, tauriConfVersion, cargoTomlVersion]);

    expect(
      versions.size,
      `Version mismatch across source files: package.json=${packageJsonVersion}, ` +
        `src-tauri/tauri.conf.json=${tauriConfVersion}, src-tauri/Cargo.toml=${cargoTomlVersion}`,
    ).toBe(1);
  });
});
