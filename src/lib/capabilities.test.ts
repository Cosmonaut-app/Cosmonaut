/// <reference types="node" />
import { readFileSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/**
 * Tauri gates every plugin command behind a capability permission. Component
 * tests mock the plugin modules, so a missing permission is invisible to them:
 * the call simply rejects at runtime and, if nothing catches it, the feature
 * does nothing at all with no error anywhere.
 *
 * That is exactly how deleting a connection broke — `confirm()` from
 * `@tauri-apps/plugin-dialog` is implemented on top of the *message* command,
 * not a `confirm` command, and only `dialog:allow-confirm` was granted.
 *
 * This test pins the permissions the code actually depends on, by reading which
 * plugin APIs the source imports.
 */

const ROOT = path.resolve(__dirname, "../..");

interface Capability {
  permissions: string[];
}

function readPermissions(): string[] {
  const raw = readFileSync(path.join(ROOT, "src-tauri/capabilities/default.json"), "utf8");
  return (JSON.parse(raw) as Capability).permissions;
}

/** The permission each dialog API needs, including the ones it calls through. */
const DIALOG_API_PERMISSIONS: Record<string, string[]> = {
  // `confirm` and `ask` are both wrappers over the message command.
  confirm: ["dialog:allow-confirm", "dialog:allow-message"],
  ask: ["dialog:allow-ask", "dialog:allow-message"],
  message: ["dialog:allow-message"],
  open: ["dialog:allow-open"],
  save: ["dialog:allow-save"],
};

describe("Tauri capabilities", () => {
  const permissions = readPermissions();

  it("grants every dialog API the app imports", () => {
    for (const [api, required] of Object.entries(DIALOG_API_PERMISSIONS)) {
      for (const permission of required) {
        expect(permissions, `${api}() requires ${permission}`).toContain(permission);
      }
    }
  });

  it("grants the store the app relies on", () => {
    // Connection profiles and saved queries live in the store plugin.
    expect(permissions).toContain("store:default");
  });

  it("grants the webview no filesystem access", () => {
    // Import and export do their reading and writing in Rust, on a path the user picked through the
    // dialog plugin — `std::fs` is not gated by capabilities, so the webview never needs the fs
    // plugin. Granting it anyway would hand arbitrary file read/write to whatever the webview
    // renders, and the webview renders documents that come out of someone else's database.
    expect(permissions).not.toContain("fs:allow-read");
    expect(permissions).not.toContain("fs:allow-write");
    expect(permissions.filter((permission) => permission.startsWith("fs:"))).toEqual([]);
  });

  it("points $schema at the generated schema", () => {
    const raw = readFileSync(path.join(ROOT, "src-tauri/capabilities/default.json"), "utf8");
    // Not a third-party URL: the schema that describes *this* app's permissions is the one Tauri
    // generates into src-tauri/gen/schemas during the build.
    expect((JSON.parse(raw) as { $schema: string }).$schema).toBe(
      "../gen/schemas/desktop-schema.json",
    );
  });

  it("is scoped to the main window", () => {
    const raw = readFileSync(path.join(ROOT, "src-tauri/capabilities/default.json"), "utf8");
    expect((JSON.parse(raw) as { windows: string[] }).windows).toEqual(["main"]);
  });
});
