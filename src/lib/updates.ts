import { relaunch } from "@tauri-apps/plugin-process";
import { check } from "@tauri-apps/plugin-updater";

/** One line for the "update available" toast. */
export function describeUpdateReady(version: string): string {
  return `Version ${version} is ready to install.`;
}

/** An update that is available to install, with the action that applies it. */
export interface AvailableUpdate {
  version: string;
  /** Downloads, installs, and relaunches into the new version. */
  apply: () => Promise<void>;
}

/**
 * Checks for a newer release.
 *
 * Returns `null` when the app is current, when no updater is configured (dev
 * builds), or when the check simply fails — an update check is a background
 * courtesy and must never surface an error or block the app. Applying is left as
 * a callback so the UI decides when, after telling the user what is about to
 * happen (a download and a restart).
 */
export async function checkForUpdate(): Promise<AvailableUpdate | null> {
  let update: Awaited<ReturnType<typeof check>>;
  try {
    update = await check();
  } catch {
    return null;
  }

  if (!update) return null;

  return {
    version: update.version,
    apply: async () => {
      await update.downloadAndInstall();
      await relaunch();
    },
  };
}
