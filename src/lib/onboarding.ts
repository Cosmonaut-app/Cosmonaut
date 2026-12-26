/**
 * First-run onboarding: shown once, to the empty install.
 *
 * "Completed" is a local flag rather than server state — onboarding is about
 * this machine's first launch, and nothing about it needs to survive a
 * reinstall or follow the user to another device.
 */
const ONBOARDING_KEY = "cosmonaut.onboardingComplete";

/** Whether onboarding has already been finished or skipped on this machine. */
export function isOnboardingComplete(): boolean {
  try {
    return localStorage.getItem(ONBOARDING_KEY) === "true";
  } catch {
    // A locked-down webview with no storage should not get stuck showing it;
    // treat that as "already seen".
    return true;
  }
}

/** Records that onboarding is done, so it does not appear again. */
export function markOnboardingComplete(): void {
  try {
    localStorage.setItem(ONBOARDING_KEY, "true");
  } catch {
    // Nothing to do: without storage the flag cannot persist, which at worst
    // shows the welcome once more next launch.
  }
}

/**
 * Whether to show the welcome screen.
 *
 * Only for a genuinely empty install, and only once connections have actually
 * loaded — evaluating before that would flash the welcome over a workspace that
 * turns out to have connections.
 */
export function shouldShowOnboarding(options: {
  hasLoaded: boolean;
  connectionCount: number;
  completed: boolean;
}): boolean {
  return options.hasLoaded && options.connectionCount === 0 && !options.completed;
}
