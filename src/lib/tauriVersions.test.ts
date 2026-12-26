import { readFileSync } from "node:fs";
import { describe, expect, it } from "vitest";

/**
 * `tauri build` refuses to package the app when an npm package and its Rust crate
 * are on different minor versions. Nothing else runs that check before a release.
 */
const npmPackages: Record<string, { version: string }> = JSON.parse(
  readFileSync("package-lock.json", "utf8"),
).packages;
const cargoLock = readFileSync("src-tauri/Cargo.lock", "utf8").replace(/\r\n/g, "\n");

const majorMinor = (version: string | undefined) => version?.split(".").slice(0, 2).join(".");
const crateVersion = (name: string) =>
  cargoLock.match(new RegExp(`name = "${name}"\nversion = "([^"]+)"`))?.[1];

describe("Tauri package versions", () => {
  const pairs = Object.keys(npmPackages)
    .map((path) => path.replace("node_modules/@tauri-apps/", ""))
    .filter((name) => name === "api" || /^plugin-[a-z-]+$/.test(name))
    .map((name) => [name, name === "api" ? "tauri" : `tauri-${name}`]);

  it("finds the packages to compare", () => {
    expect(pairs.length).toBeGreaterThan(1);
  });

  it.each(pairs)("@tauri-apps/%s matches the %s crate", (name, crate) => {
    expect(majorMinor(npmPackages[`node_modules/@tauri-apps/${name}`].version)).toBe(
      majorMinor(crateVersion(crate)),
    );
  });
});
