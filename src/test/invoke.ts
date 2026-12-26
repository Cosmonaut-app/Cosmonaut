import { invoke } from "@tauri-apps/api/core";
import { type Mock, vi } from "vitest";

/** The mocked Tauri transport installed in `setup.ts`. */
export const mockInvoke = invoke as unknown as Mock;

/**
 * Routes each Tauri command name to a canned response.
 *
 * Commands are dispatched by name rather than call order so tests stay readable
 * when a store action fires several commands (e.g. save-then-reload).
 * An unrouted command fails loudly instead of returning undefined, which would
 * otherwise surface much later as a confusing assertion failure.
 */
export function routeInvoke(routes: Record<string, unknown | ((args: never) => unknown)>): void {
  mockInvoke.mockImplementation(async (command: string, args: unknown) => {
    if (!(command in routes)) {
      throw new Error(`Unexpected Tauri command in test: "${command}"`);
    }
    const route = routes[command];
    return typeof route === "function" ? route(args as never) : route;
  });
}

/** Records the arguments each command was invoked with, in call order. */
export function invocationsOf(command: string): unknown[] {
  return mockInvoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
}

/** Makes the named command reject, leaving all other routes intact. */
export function failCommand(command: string, message: string): void {
  const previous = mockInvoke.getMockImplementation();
  mockInvoke.mockImplementation(async (name: string, args: unknown) => {
    if (name === command) throw new Error(message);
    if (!previous) throw new Error(`Unexpected Tauri command in test: "${name}"`);
    return previous(name, args);
  });
}

/** Resets the transport between tests that install their own routes. */
export function resetInvoke(): void {
  mockInvoke.mockReset();
  vi.clearAllMocks();
}
