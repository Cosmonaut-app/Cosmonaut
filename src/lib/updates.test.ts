import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";
import { beforeEach, describe, expect, it, type Mock, vi } from "vitest";
import { checkForUpdate, describeUpdateReady } from "./updates";

vi.mock("@tauri-apps/plugin-updater", () => ({ check: vi.fn() }));
vi.mock("@tauri-apps/plugin-process", () => ({ relaunch: vi.fn(async () => {}) }));

const checkMock = check as unknown as Mock;
const relaunchMock = relaunch as unknown as Mock;

describe("describeUpdateReady", () => {
  it("names the version that is ready", () => {
    expect(describeUpdateReady("1.2.0")).toContain("1.2.0");
  });
});

describe("checkForUpdate", () => {
  beforeEach(() => {
    checkMock.mockReset();
    relaunchMock.mockReset();
  });

  it("reports no update when the app is current", async () => {
    checkMock.mockResolvedValue(null);

    expect(await checkForUpdate()).toBeNull();
  });

  it("stays silent when the check fails, so it never interrupts the app", async () => {
    // Offline, or a dev build with no updater configured.
    checkMock.mockRejectedValue(new Error("no updater"));

    expect(await checkForUpdate()).toBeNull();
  });

  it("surfaces an available update with the version and an apply action", async () => {
    const downloadAndInstall = vi.fn(async () => {});
    checkMock.mockResolvedValue({ version: "2.0.0", downloadAndInstall });

    const update = await checkForUpdate();

    expect(update?.version).toBe("2.0.0");
  });

  it("downloads, installs, then relaunches when applied", async () => {
    const order: string[] = [];
    const downloadAndInstall = vi.fn(async () => {
      order.push("install");
    });
    relaunchMock.mockImplementation(async () => {
      order.push("relaunch");
    });
    checkMock.mockResolvedValue({ version: "2.0.0", downloadAndInstall });

    const update = await checkForUpdate();
    await update?.apply();

    expect(downloadAndInstall).toHaveBeenCalledOnce();
    expect(relaunchMock).toHaveBeenCalledOnce();
    // Restart only after the new version is on disk.
    expect(order).toEqual(["install", "relaunch"]);
  });
});
