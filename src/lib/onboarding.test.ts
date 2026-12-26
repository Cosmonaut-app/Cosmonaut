import { beforeEach, describe, expect, it } from "vitest";
import { isOnboardingComplete, markOnboardingComplete, shouldShowOnboarding } from "./onboarding";

describe("shouldShowOnboarding", () => {
  it("shows the welcome to an empty install once connections have loaded", () => {
    expect(shouldShowOnboarding({ hasLoaded: true, connectionCount: 0, completed: false })).toBe(
      true,
    );
  });

  it("waits until connections have actually loaded", () => {
    // Before the first load, an empty list is unknown, not proven empty — showing
    // the welcome then would flash it over a workspace that has connections.
    expect(shouldShowOnboarding({ hasLoaded: false, connectionCount: 0, completed: false })).toBe(
      false,
    );
  });

  it("stays hidden once there is at least one connection", () => {
    expect(shouldShowOnboarding({ hasLoaded: true, connectionCount: 1, completed: false })).toBe(
      false,
    );
  });

  it("never returns after it has been completed or skipped", () => {
    expect(shouldShowOnboarding({ hasLoaded: true, connectionCount: 0, completed: true })).toBe(
      false,
    );
  });
});

describe("onboarding completion flag", () => {
  beforeEach(() => {
    localStorage.clear();
  });

  it("is not complete on a fresh install", () => {
    expect(isOnboardingComplete()).toBe(false);
  });

  it("stays complete once marked", () => {
    markOnboardingComplete();
    expect(isOnboardingComplete()).toBe(true);
  });
});
