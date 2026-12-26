import "@testing-library/jest-dom/vitest";
import { cleanup } from "@testing-library/react";
import React from "react";
import { afterEach, vi } from "vitest";

// Every Tauri command goes through `invoke`. Tests run outside the Tauri
// runtime, where the real `invoke` would reject, so the transport is mocked
// once here and each test controls the responses via `routeInvoke`.
vi.mock("@tauri-apps/api/core", () => ({
  invoke: vi.fn(),
}));

// Tauri's event bus and native dialogs have no browser equivalent. `listen`
// resolves to an unsubscribe fn so components can register and clean up; tests
// that need to emit events drive the captured handler directly.
vi.mock("@tauri-apps/api/event", () => ({
  listen: vi.fn(async () => () => {}),
  emit: vi.fn(async () => {}),
}));

// `getVersion` reads the version bundled by the Tauri runtime; outside that
// runtime (this test environment) it has no real answer, so it is mocked to
// resolve to a fixed value. Tests that need the rejection path override this
// mock directly.
vi.mock("@tauri-apps/api/app", () => ({
  getVersion: vi.fn(async () => "9.9.9"),
}));

vi.mock("@tauri-apps/plugin-dialog", () => ({
  open: vi.fn(async () => null),
  save: vi.fn(async () => null),
  confirm: vi.fn(async () => true),
  message: vi.fn(async () => {}),
}));

// Monaco needs canvas/worker APIs jsdom lacks. A textarea keeps the editor's
// contract — a value and an onChange — so components that read or write editor
// content stay testable.
vi.mock("@monaco-editor/react", () => ({
  default: ({
    value,
    onChange,
  }: {
    value?: string;
    onChange?: (value: string | undefined) => void;
  }) =>
    React.createElement("textarea", {
      "data-testid": "monaco-editor",
      value: value ?? "",
      onChange: (event: React.ChangeEvent<HTMLTextAreaElement>) => onChange?.(event.target.value),
    }),
  useMonaco: () => null,
  loader: { config: vi.fn(), init: vi.fn(async () => ({})) },
}));

const themeState = { theme: "system", resolvedTheme: "dark" };
const setThemeMock = vi.fn((next: string) => {
  themeState.theme = next;
});

vi.mock("next-themes", () => ({
  useTheme: () => ({
    theme: themeState.theme,
    resolvedTheme: themeState.resolvedTheme,
    setTheme: setThemeMock,
  }),
  ThemeProvider: ({ children }: { children?: React.ReactNode }) => children,
}));

export { setThemeMock, themeState };

/**
 * In-memory `Storage` implementation.
 *
 * The jsdom build used here does not expose `window.localStorage`, and the
 * query store persists history and favorites through it. Supplying our own
 * keeps those code paths exercised and makes the contents assertable, rather
 * than depending on what a given jsdom version happens to provide.
 */
function createMemoryStorage(): Storage {
  let entries = new Map<string, string>();
  return {
    get length() {
      return entries.size;
    },
    key: (index: number) => [...entries.keys()][index] ?? null,
    getItem: (key: string) => entries.get(key) ?? null,
    setItem: (key: string, value: string) => {
      entries.set(key, String(value));
    },
    removeItem: (key: string) => {
      entries.delete(key);
    },
    clear: () => {
      entries = new Map();
    },
  } satisfies Storage;
}

const memoryStorage = createMemoryStorage();
for (const target of [globalThis, window]) {
  Object.defineProperty(target, "localStorage", {
    value: memoryStorage,
    configurable: true,
    writable: true,
  });
}

afterEach(() => {
  cleanup();
  vi.clearAllMocks();
  window.localStorage.clear();
  themeState.theme = "system";
  themeState.resolvedTheme = "dark";
});

// Radix primitives (Select, Popover, ContextMenu) call these during layout and
// jsdom does not implement them; without stubs any dialog test throws.
if (!Element.prototype.hasPointerCapture) {
  Element.prototype.hasPointerCapture = () => false;
  Element.prototype.setPointerCapture = () => {};
  Element.prototype.releasePointerCapture = () => {};
}
if (!Element.prototype.scrollIntoView) {
  Element.prototype.scrollIntoView = () => {};
}
if (!window.matchMedia) {
  window.matchMedia = (query: string) =>
    ({
      matches: false,
      media: query,
      onchange: null,
      addListener: () => {},
      removeListener: () => {},
      addEventListener: () => {},
      removeEventListener: () => {},
      dispatchEvent: () => false,
    }) as unknown as MediaQueryList;
}
if (!window.ResizeObserver) {
  window.ResizeObserver = class {
    observe() {}
    unobserve() {}
    disconnect() {}
  } as unknown as typeof ResizeObserver;
}

// jsdom gives every element a zero-sized layout box, which makes
// @tanstack/react-virtual conclude nothing is on screen and render no rows —
// virtualized tables would then be untestable. Reporting a viewport-sized box
// lets the virtualizer emit its rows; `estimateSize` still drives row height.
const VIRTUAL_VIEWPORT_HEIGHT = 800;
const VIRTUAL_VIEWPORT_WIDTH = 1200;

Object.defineProperty(HTMLElement.prototype, "offsetHeight", {
  configurable: true,
  get(this: HTMLElement) {
    return VIRTUAL_VIEWPORT_HEIGHT;
  },
});
Object.defineProperty(HTMLElement.prototype, "offsetWidth", {
  configurable: true,
  get(this: HTMLElement) {
    return VIRTUAL_VIEWPORT_WIDTH;
  },
});
Object.defineProperty(HTMLElement.prototype, "clientHeight", {
  configurable: true,
  get(this: HTMLElement) {
    return VIRTUAL_VIEWPORT_HEIGHT;
  },
});
Object.defineProperty(HTMLElement.prototype, "clientWidth", {
  configurable: true,
  get(this: HTMLElement) {
    return VIRTUAL_VIEWPORT_WIDTH;
  },
});
