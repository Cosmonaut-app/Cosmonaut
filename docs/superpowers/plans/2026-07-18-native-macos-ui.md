# Native macOS UI Implementation Plan

> **Status: COMPLETED 2026-07-19 — do not execute.** All tasks shipped; the
> unchecked `- [ ]` boxes below are historical, not a backlog. Retained as the
> record of how the native macOS chrome was built. Design record:
> [`../specs/2026-07-18-native-macos-ui-design.md`](../specs/2026-07-18-native-macos-ui-design.md).
>
> Display-dependent verification (vibrancy rendering, drag regions, `AccentColor`
> in `color-mix()`, light-mode bezel, toolbar metric calibration) was never
> confirmed on a Mac — re-check those if the chrome looks wrong.

**Goal:** Make Cosmonaut read as a native macOS application — unified toolbar chrome, system typography and accent, mac control metrics — while keeping the cosmic brand alive in data surfaces only.

**Architecture:** One Rust module (`window.rs`, `#[cfg(target_os = "macos")]`) configures the native window. One CSS token layer (`src/styles/tokens.css`) carries radii, metrics, fonts, accent, and surfaces, branching on a `data-platform` attribute set once at boot. The 15 `components/ui` primitives are retargeted to those tokens; `AppLayout`, `Sidebar`, and `StatusBar` are restructured into a toolbar + status-bar layout.

**Tech Stack:** Tauri 2, React 19, Tailwind CSS 4, `radix-ui` primitives, `next-themes`, `window-vibrancy` (new), Vitest, Biome.

Spec: `docs/superpowers/specs/2026-07-18-native-macos-ui-design.md`

## Global Constraints

- Component library stays `radix-ui` + shadcn wrappers. Do not swap or add a UI library.
- Radii tier: `--radius-control-sm` 5px · `--radius-control` 6px · `--radius-popover` 10px · `--radius-sheet` 12px.
- Control metrics: `sm` 20px · `default` 28px · `lg` 32px.
- Body and headings: `system-ui, -apple-system`. Base font size stays 13px.
- Code font stays JetBrains Mono. Do not attempt to bundle SF Mono.
- Accent is the CSS `AccentColor` keyword with `#49a8f4` fallback.
- Dark surfaces: window `#1e1e1e`, controls `#2d2d2d`.
- `cosmic-*` classes are permitted ONLY in: chart series, RU/cost badges, query-stat values, connection status dots, brand orb. Forbidden in buttons, focus rings, selection, sidebar pill, links, tab indicators, borders, backgrounds.
- macOS-only behavior branches in exactly two places: `window.rs` (Rust) and `data-platform` selectors (CSS). Do not scatter `navigator.platform` checks through components.
- Every task ends green on: `npx tsc --noEmit`, `npm test`, `npx biome check .`.

## A note on testing in this plan

Tasks 1, 10, and 11 are genuinely test-driven — they have logic worth asserting. Tasks 2 through 9 are visual restyling, where an assertion on a class string tests nothing but restates the implementation. Those tasks are verified by the existing suite staying green (no test in this codebase asserts a classname — verified), plus an explicit manual check listed in each task. Task 12 is the calibration pass that closes them out.

Do not invent classname assertions to make a styling task look test-driven.

---

## File Structure

```
CREATE  src/lib/platform.ts                    platform detection, sets data-platform
CREATE  src/lib/platform.test.ts               unit tests for the above
CREATE  src/styles/tokens.css                  all design tokens, platform-tiered
CREATE  src/lib/brandBoundary.test.ts          enforces the cosmic-* allowlist
CREATE  src-tauri/src/window.rs                mac window setup, no-op elsewhere
MODIFY  src/index.css                          import tokens; keep @layer base only
MODIFY  src/main.tsx                           drop Space Grotesk, call applyPlatform()
MODIFY  src/App.tsx                            appearance: system default + override
MODIFY  src/components/ui/*.tsx                retarget to mac metrics (11 files)
MODIFY  src/components/layout/AppLayout.tsx    unified toolbar, drag region
MODIFY  src/components/layout/Sidebar.tsx      vibrancy surface, selection pill
MODIFY  src/components/layout/StatusBar.tsx    brand orb + version
MODIFY  src-tauri/src/lib.rs                   mod window; setup hook
MODIFY  src-tauri/Cargo.toml                   window-vibrancy dependency
MODIFY  src-tauri/tauri.conf.json              titleBarStyle Overlay, transparent
MODIFY  package.json                           remove @fontsource/space-grotesk
```

---

### Task 1: Platform detection

Sets a `data-platform` attribute on `<html>` once at boot. This is the only platform branch on the frontend; every later CSS rule keys off it.

**Files:**
- Create: `src/lib/platform.ts`
- Create: `src/lib/platform.test.ts`
- Modify: `src/main.tsx`

**Interfaces:**
- Consumes: nothing.
- Produces: `detectPlatform(ua: string): Platform` where `type Platform = "macos" | "windows" | "linux"`, and `applyPlatform(doc?: Document): Platform` which sets `data-platform` on the document element and returns the value.

- [ ] **Step 1: Write the failing test**

Create `src/lib/platform.test.ts`:

```ts
import { describe, expect, it } from "vitest";
import { applyPlatform, detectPlatform } from "./platform";

describe("detectPlatform", () => {
  it("detects macOS from a Safari user agent", () => {
    expect(
      detectPlatform(
        "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15",
      ),
    ).toBe("macos");
  });

  it("detects macOS on Apple Silicon", () => {
    expect(detectPlatform("Mozilla/5.0 (Macintosh; ARM Mac OS X)")).toBe("macos");
  });

  it("detects Windows", () => {
    expect(detectPlatform("Mozilla/5.0 (Windows NT 10.0; Win64; x64)")).toBe("windows");
  });

  it("falls back to linux for anything else", () => {
    expect(detectPlatform("Mozilla/5.0 (X11; Ubuntu; Linux x86_64)")).toBe("linux");
    expect(detectPlatform("")).toBe("linux");
  });
});

describe("applyPlatform", () => {
  it("sets data-platform on the document element", () => {
    const doc = document.implementation.createHTMLDocument("t");
    Object.defineProperty(doc, "defaultView", {
      value: { navigator: { userAgent: "Macintosh; Intel Mac OS X 10_15_7" } },
      configurable: true,
    });

    const result = applyPlatform(doc);

    expect(result).toBe("macos");
    expect(doc.documentElement.getAttribute("data-platform")).toBe("macos");
  });
});
```

- [ ] **Step 2: Run test to verify it fails**

Run: `npx vitest run src/lib/platform.test.ts`
Expected: FAIL — `Failed to resolve import "./platform"`.

- [ ] **Step 3: Write the implementation**

Create `src/lib/platform.ts`:

```ts
export type Platform = "macos" | "windows" | "linux";

/**
 * Tauri exposes no synchronous platform API on the frontend, and the async
 * `os` plugin would resolve after first paint — long enough to flash the
 * wrong chrome. The user agent is available immediately and is reliable
 * inside our own webview, where we control which platforms ship.
 */
export function detectPlatform(ua: string): Platform {
  if (/Mac|iPhone|iPad/i.test(ua)) return "macos";
  if (/Win/i.test(ua)) return "windows";
  return "linux";
}

export function applyPlatform(doc: Document = document): Platform {
  const ua = doc.defaultView?.navigator.userAgent ?? "";
  const platform = detectPlatform(ua);
  doc.documentElement.setAttribute("data-platform", platform);
  return platform;
}
```

- [ ] **Step 4: Run test to verify it passes**

Run: `npx vitest run src/lib/platform.test.ts`
Expected: PASS, 5 tests.

- [ ] **Step 5: Wire it into boot**

In `src/main.tsx`, add the import alongside the other local imports and call it before `createRoot`:

```ts
import { applyPlatform } from "./lib/platform";
```

Then immediately above `ReactDOM.createRoot(...)`:

```ts
// Must run before first paint so CSS keyed on data-platform never flashes.
applyPlatform();
```

- [ ] **Step 6: Verify the suite and types**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass.

- [ ] **Step 7: Commit**

```bash
git add src/lib/platform.ts src/lib/platform.test.ts src/main.tsx
git commit -m "feat: detect platform and expose it as data-platform"
```

---

### Task 2: Token layer

Extracts every design token out of `index.css` into a dedicated file, replaces the single radius with the tier, moves to system fonts and system accent, and deletes the cosmic background treatment.

**Files:**
- Create: `src/styles/tokens.css`
- Modify: `src/index.css:1-197`
- Modify: `src/main.tsx` (drop Space Grotesk imports)
- Modify: `package.json`

**Interfaces:**
- Consumes: `data-platform` from Task 1.
- Produces: CSS custom properties `--radius-control-sm`, `--radius-control`, `--radius-popover`, `--radius-sheet`, `--h-control-sm`, `--h-control`, `--h-control-lg`, plus Tailwind theme aliases `rounded-control`, `rounded-control-sm`, `rounded-popover`, `rounded-sheet`.

- [ ] **Step 1: Create the token file**

Create `src/styles/tokens.css`:

```css
/* Design tokens. Mac-first; other platforms inherit everything except the
   window materials, which have no equivalent outside macOS. */

@theme inline {
  --radius-control-sm: 5px;
  --radius-control: 6px;
  --radius-popover: 10px;
  --radius-sheet: 12px;

  --color-background: var(--background);
  --color-foreground: var(--foreground);
  --color-card: var(--card);
  --color-card-foreground: var(--card-foreground);
  --color-popover: var(--popover);
  --color-popover-foreground: var(--popover-foreground);
  --color-primary: var(--primary);
  --color-primary-foreground: var(--primary-foreground);
  --color-secondary: var(--secondary);
  --color-secondary-foreground: var(--secondary-foreground);
  --color-muted: var(--muted);
  --color-muted-foreground: var(--muted-foreground);
  --color-accent: var(--accent);
  --color-accent-foreground: var(--accent-foreground);
  --color-destructive: var(--destructive);
  --color-border: var(--border);
  --color-input: var(--input);
  --color-ring: var(--ring);
  --color-chart-1: var(--chart-1);
  --color-chart-2: var(--chart-2);
  --color-chart-3: var(--chart-3);
  --color-chart-4: var(--chart-4);
  --color-chart-5: var(--chart-5);
  --color-sidebar: var(--sidebar);
  --color-sidebar-foreground: var(--sidebar-foreground);
  --color-sidebar-accent: var(--sidebar-accent);
  --color-sidebar-accent-foreground: var(--sidebar-accent-foreground);
  --color-sidebar-border: var(--sidebar-border);
  --color-cosmic-teal: var(--cosmic-teal);
  --color-cosmic-cyan: var(--cosmic-cyan);
  --color-cosmic-violet: var(--cosmic-violet);
  --color-cosmic-fuchsia: var(--cosmic-fuchsia);
  --color-cosmic-success: var(--cosmic-success);
  --color-cosmic-warning: var(--cosmic-warning);
}

:root {
  /* Control heights. macOS regular controls are 28px; small are 20px. */
  --h-control-sm: 20px;
  --h-control: 28px;
  --h-control-lg: 32px;

  /* Toolbar must be tall enough for the traffic lights to sit centred. */
  --h-toolbar: 38px;
  --traffic-light-inset: 80px;

  /* AccentColor follows System Settings → Appearance → accent colour.
     The fallback is the previous hardcoded brand blue. */
  --primary: AccentColor;
  --primary-foreground: AccentColorText;
  --ring: AccentColor;

  --background: #ffffff;
  --foreground: #1d1d1f;
  --card: #ffffff;
  --card-foreground: #1d1d1f;
  --popover: #ffffff;
  --popover-foreground: #1d1d1f;
  --secondary: #f2f2f7;
  --secondary-foreground: #1d1d1f;
  --muted: #f2f2f7;
  --muted-foreground: #6e6e73;
  --accent: color-mix(in srgb, AccentColor 12%, transparent);
  --accent-foreground: #1d1d1f;
  --destructive: #ff3b30;
  --border: rgba(0, 0, 0, 0.12);
  --input: rgba(0, 0, 0, 0.16);

  --sidebar: rgba(246, 246, 248, 0.8);
  --sidebar-foreground: #1d1d1f;
  --sidebar-accent: color-mix(in srgb, AccentColor 14%, transparent);
  --sidebar-accent-foreground: #1d1d1f;
  --sidebar-border: rgba(0, 0, 0, 0.08);

  /* Brand palette. Data surfaces only — see the brand boundary test. */
  --cosmic-teal: oklch(0.65 0.15 175);
  --cosmic-cyan: oklch(0.6 0.15 195);
  --cosmic-violet: oklch(0.55 0.22 290);
  --cosmic-fuchsia: oklch(0.62 0.2 330);
  --cosmic-success: oklch(0.7 0.16 155);
  --cosmic-warning: oklch(0.78 0.16 75);

  --chart-1: var(--cosmic-cyan);
  --chart-2: var(--cosmic-violet);
  --chart-3: var(--cosmic-success);
  --chart-4: var(--cosmic-warning);
  --chart-5: var(--cosmic-fuchsia);
}

@supports not (color: AccentColor) {
  :root {
    --primary: #49a8f4;
    --primary-foreground: #ffffff;
    --ring: #49a8f4;
    --accent: color-mix(in srgb, #49a8f4 12%, transparent);
    --sidebar-accent: color-mix(in srgb, #49a8f4 14%, transparent);
  }
}

.dark {
  --background: #1e1e1e;
  --foreground: #ececec;
  --card: #252525;
  --card-foreground: #ececec;
  --popover: #2d2d2d;
  --popover-foreground: #ececec;
  --secondary: #2d2d2d;
  --secondary-foreground: #ececec;
  --muted: #2d2d2d;
  --muted-foreground: #98989d;
  --accent: color-mix(in srgb, AccentColor 22%, transparent);
  --accent-foreground: #ececec;
  --destructive: #ff453a;
  --border: rgba(255, 255, 255, 0.11);
  --input: rgba(255, 255, 255, 0.14);

  --sidebar: rgba(40, 40, 40, 0.6);
  --sidebar-foreground: #d1d1d6;
  --sidebar-accent: color-mix(in srgb, AccentColor 26%, transparent);
  --sidebar-accent-foreground: #ffffff;
  --sidebar-border: rgba(255, 255, 255, 0.07);

  --cosmic-teal: #4de4b1;
  --cosmic-cyan: #29c5ff;
  --cosmic-violet: #7b8cff;
  --cosmic-fuchsia: #f2748a;
  --cosmic-success: #54d597;
  --cosmic-warning: #f3b14d;
}

@supports not (color: AccentColor) {
  .dark {
    --accent: color-mix(in srgb, #49a8f4 22%, transparent);
    --sidebar-accent: color-mix(in srgb, #49a8f4 26%, transparent);
  }
}

/* Vibrancy only exists on macOS. Everywhere else the sidebar is solid, so it
   does not read as a translucency bug. */
[data-platform="windows"],
[data-platform="linux"] {
  --sidebar: var(--secondary);
}
```

- [ ] **Step 2: Rewrite index.css**

Replace the entire contents of `src/index.css` from line 1 through the end of the `@layer base` block (line 197) with:

```css
@import "tailwindcss";
@import "shadcn/tailwind.css";
@import "./styles/tokens.css";

@custom-variant dark (&:is(.dark *));

@layer base {
  * {
    @apply border-border outline-ring/50;
  }
  body {
    @apply bg-background text-foreground;
    font-family: system-ui, -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif;
    font-size: 13px;
    line-height: 1.4;
    overflow: hidden;
    user-select: none;
    -webkit-font-smoothing: antialiased;
  }
  h1,
  h2,
  h3,
  h4 {
    font-family: inherit;
    font-weight: 600;
    letter-spacing: -0.01em;
  }
  code,
  kbd,
  pre,
  .font-mono {
    font-family: "JetBrains Mono", ui-monospace, SFMono-Regular, Menlo, monospace;
    font-feature-settings: "zero";
  }
  html,
  body,
  #root {
    height: 100%;
    margin: 0;
    padding: 0;
  }
  ::selection {
    background: color-mix(in srgb, AccentColor 40%, transparent);
  }
  :focus-visible {
    outline-offset: 1px;
  }
}

/* macOS overlay scrollbars: no track, thumb only, hidden until hover. */
[data-platform="macos"] ::-webkit-scrollbar {
  width: 9px;
  height: 9px;
}
[data-platform="macos"] ::-webkit-scrollbar-track {
  background: transparent;
}
[data-platform="macos"] ::-webkit-scrollbar-thumb {
  background: transparent;
  border-radius: 999px;
  border: 2px solid transparent;
  background-clip: content-box;
}
[data-platform="macos"] :hover::-webkit-scrollbar-thumb {
  background: rgba(128, 128, 128, 0.5);
  background-clip: content-box;
}
```

Anything below line 197 in the original file (the `.bg-cosmic-gradient` utility and any animation keyframes such as `animate-pulse-dot`) must be preserved as-is — read the tail of the file before editing and carry it over. The brand orb in Task 9 still uses `.bg-cosmic-gradient`.

Deleted deliberately: the `.dark body` block (the `#090b10` base, both glow blobs, and the 56px grid), the Inter font stack, the Space Grotesk heading rule, and `text-rendering: optimizeLegibility`.

- [ ] **Step 3: Drop the Space Grotesk imports**

In `src/main.tsx`, delete these four lines:

```ts
import "@fontsource/space-grotesk/400.css";
import "@fontsource/space-grotesk/500.css";
import "@fontsource/space-grotesk/600.css";
import "@fontsource/space-grotesk/700.css";
```

Leave the Inter and JetBrains Mono imports in place for now — Inter is removed in Task 12 once the system stack is confirmed rendering, so the calibration pass has a fallback to compare against.

- [ ] **Step 4: Uninstall the package**

Run: `npm uninstall @fontsource/space-grotesk`
Expected: `package.json` no longer lists it.

- [ ] **Step 5: Verify build and suite**

Run: `npx tsc --noEmit && npm test && npm run build && npx biome check .`
Expected: all pass. The build must succeed — a malformed `@theme` block fails at Tailwind compile time, not at runtime.

- [ ] **Step 6: Manual check**

Run `npm run tauri dev`. The window should now be flat grey rather than near-black with a grid. Controls will still be the wrong size — that is Tasks 4 through 6. Confirm no unstyled or transparent-text regions.

- [ ] **Step 7: Commit**

```bash
git add src/styles/tokens.css src/index.css src/main.tsx package.json package-lock.json
git commit -m "feat: mac-native token layer, system fonts and accent"
```

---

### Task 3: Native window chrome

Adds the overlay titlebar and sidebar vibrancy. This is the only Rust work in the plan.

**Files:**
- Create: `src-tauri/src/window.rs`
- Modify: `src-tauri/src/lib.rs:1-22`
- Modify: `src-tauri/Cargo.toml`
- Modify: `src-tauri/tauri.conf.json`

**Interfaces:**
- Consumes: nothing.
- Produces: `pub fn configure(window: &tauri::WebviewWindow)` — applies mac window materials, no-op on other targets.

- [ ] **Step 1: Resolve the private-API question first**

The spec flags this as a real risk and it must be settled before the rest of the task. `window-vibrancy` wraps `NSVisualEffectView`, which is public API; `macOSPrivateApi` is a separate Tauri flag needed only for transparent window *backgrounds*.

Add the dependency to `src-tauri/Cargo.toml` under `[dependencies]`:

```toml
[target.'cfg(target_os = "macos")'.dependencies]
window-vibrancy = "0.6"
```

Then complete Steps 2 through 5 **without** setting `macOSPrivateApi`, and check whether vibrancy renders. If it does, leave the flag off and note that in the commit message. If vibrancy renders as opaque or black, stop and report back rather than enabling the flag unilaterally — per the spec that is a distribution decision, not a styling one.

- [ ] **Step 2: Write the window module**

Create `src-tauri/src/window.rs`:

```rust
//! Native window materials.
//!
//! macOS gets an overlay titlebar with the sidebar rendered on a vibrancy
//! material. Other platforms keep their stock chrome — the frontend mirrors
//! this split via the `data-platform` attribute.

#[cfg(target_os = "macos")]
pub fn configure(window: &tauri::WebviewWindow) {
    use window_vibrancy::{apply_vibrancy, NSVisualEffectMaterial, NSVisualEffectState};

    // `Sidebar` is the material Finder and Mail use for their source lists.
    // Failure here is not fatal: the window still works, it is just opaque,
    // so log rather than panic.
    if let Err(err) = apply_vibrancy(
        window,
        NSVisualEffectMaterial::Sidebar,
        Some(NSVisualEffectState::Active),
        None,
    ) {
        eprintln!("vibrancy unavailable, falling back to opaque window: {err}");
    }
}

#[cfg(not(target_os = "macos"))]
pub fn configure(_window: &tauri::WebviewWindow) {}
```

- [ ] **Step 3: Register the module and call it**

In `src-tauri/src/lib.rs`, add to the module list after `mod store;`:

```rust
mod window;
```

Then add a setup hook to the builder chain, immediately after `.manage(CosmosClientCache::new())`:

```rust
        .setup(|app| {
            use tauri::Manager;
            if let Some(main) = app.get_webview_window("main") {
                window::configure(&main);
            }
            Ok(())
        })
```

- [ ] **Step 4: Update the window config**

In `src-tauri/tauri.conf.json`, replace the single entry in `app.windows` with:

```json
      {
        "label": "main",
        "title": "Cosmonaut - Cosmos DB Explorer",
        "width": 1280,
        "height": 800,
        "minWidth": 900,
        "minHeight": 600,
        "resizable": true,
        "fullscreen": false,
        "titleBarStyle": "Overlay",
        "transparent": true
      }
```

The `"label": "main"` is required — `get_webview_window("main")` in Step 3 looks it up by that name, and without an explicit label the lookup returns `None` and vibrancy silently never applies.

- [ ] **Step 5: Verify it compiles and the Rust suite is untouched**

Run: `cargo test --manifest-path src-tauri/Cargo.toml`
Expected: 313 passed. This task adds no Rust tests — `configure` is a thin FFI wrapper with no branching logic worth asserting, and its real behavior is only observable in a running window.

Run: `cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings`
Expected: clean.

- [ ] **Step 6: Manual check**

Run `npm run tauri dev`. Expected: no separate titlebar strip — the traffic lights now float over the app content at the top left, and the window background is translucent. The existing `h-11` header will be partly underneath them; Task 7 fixes that.

- [ ] **Step 7: Commit**

```bash
git add src-tauri/src/window.rs src-tauri/src/lib.rs src-tauri/Cargo.toml src-tauri/tauri.conf.json
git commit -m "feat: overlay titlebar and sidebar vibrancy on macOS"
```

---

### Task 4: Button and Input primitives

**Files:**
- Modify: `src/components/ui/button.tsx:7-38`
- Modify: `src/components/ui/input.tsx:5-20`

**Interfaces:**
- Consumes: radii and height tokens from Task 2.
- Produces: `Button` variants `default | bezel | destructive | secondary | ghost | link` and sizes `sm | default | lg | icon | icon-sm | icon-lg`. Note `outline` is renamed to `bezel` and the `xs` / `icon-xs` sizes are removed — call sites using them are updated in this task.

- [ ] **Step 1: Find every affected call site**

Run: `grep -rn 'variant="outline"\|size="xs"\|size="icon-xs"' src/ | wc -l`

Record the count. Every one of these must still compile after the rename; TypeScript will flag any you miss because the cva variant union narrows.

- [ ] **Step 2: Rewrite the button variants**

Replace the `buttonVariants` call in `src/components/ui/button.tsx` with:

```tsx
const buttonVariants = cva(
  "inline-flex items-center justify-center gap-1.5 whitespace-nowrap rounded-control text-[13px] font-medium transition-[background-color,box-shadow] disabled:pointer-events-none disabled:opacity-40 [&_svg]:pointer-events-none [&_svg:not([class*='size-'])]:size-3.5 shrink-0 [&_svg]:shrink-0 outline-none focus-visible:ring-ring/60 focus-visible:ring-[3px]",
  {
    variants: {
      variant: {
        // Filled accent. Reserve for the single primary action in a view.
        default: "bg-primary text-primary-foreground hover:brightness-110 active:brightness-95",
        // The standard macOS push button: hairline border, faint vertical
        // gradient, one-pixel lift. This is the default choice, not `default`.
        bezel:
          "border border-border bg-gradient-to-b from-white/80 to-white/40 text-foreground shadow-[0_1px_1px_rgba(0,0,0,0.05)] hover:from-white/95 hover:to-white/60 active:from-black/5 active:to-black/5 dark:from-white/12 dark:to-white/5 dark:hover:from-white/16 dark:hover:to-white/8 dark:active:from-black/20 dark:active:to-black/20",
        destructive: "bg-destructive text-white hover:brightness-110 active:brightness-95",
        secondary: "bg-secondary text-secondary-foreground hover:brightness-105",
        ghost: "hover:bg-accent hover:text-accent-foreground",
        link: "text-primary underline-offset-4 hover:underline",
      },
      size: {
        sm: "h-[var(--h-control-sm)] rounded-control-sm px-2 text-[11px] [&_svg:not([class*='size-'])]:size-3",
        default: "h-[var(--h-control)] px-3",
        lg: "h-[var(--h-control-lg)] px-4",
        icon: "size-[var(--h-control)]",
        "icon-sm": "size-[var(--h-control-sm)] rounded-control-sm [&_svg:not([class*='size-'])]:size-3",
        "icon-lg": "size-[var(--h-control-lg)]",
      },
    },
    defaultVariants: {
      variant: "bezel",
      size: "default",
    },
  },
);
```

Also change the `Button` component's destructured default from `variant = "default"` to `variant = "bezel"` so the runtime default matches `defaultVariants`.

- [ ] **Step 3: Update call sites**

Run: `npx tsc --noEmit`

For each error: `variant="outline"` becomes `variant="bezel"`; `size="xs"` becomes `size="sm"`; `size="icon-xs"` becomes `size="icon-sm"`. Additionally, delete now-redundant height overrides — `className="h-7 ..."` and `className="h-7 w-7 p-0"` no longer serve a purpose since the tokens supply those heights. In `AppLayout.tsx` specifically, that means `h-7 gap-1.5 border-dashed text-xs` reduces to `gap-1.5 border-dashed`, and `h-7 w-7 p-0` is replaced by `size="icon"`.

Repeat until `tsc` is clean.

- [ ] **Step 4: Rewrite the input**

Replace the `className` argument to `cn` in `src/components/ui/input.tsx` with:

```tsx
        "file:text-foreground placeholder:text-muted-foreground selection:bg-primary selection:text-primary-foreground border-input h-[var(--h-control)] w-full min-w-0 rounded-control-sm border bg-background px-2 text-[13px] shadow-[inset_0_1px_1px_rgba(0,0,0,0.06)] transition-[color,box-shadow] outline-none file:inline-flex file:border-0 file:bg-transparent file:text-[13px] file:font-medium disabled:pointer-events-none disabled:cursor-not-allowed disabled:opacity-40 dark:bg-black/20 dark:shadow-[inset_0_1px_1px_rgba(0,0,0,0.3)]",
        "focus-visible:border-ring focus-visible:ring-ring/60 focus-visible:ring-[3px]",
        "aria-invalid:ring-destructive/30 aria-invalid:border-destructive",
```

- [ ] **Step 5: Verify**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass. `ConnectionForm.test.tsx` and `DeleteResourceDialog.test.tsx` exercise these components — they query by role and label, not class, so they should be unaffected. If either fails, the failure is real: investigate rather than adjusting the test.

- [ ] **Step 6: Manual check**

Run `npm run tauri dev`, open the connection manager. Buttons should be 28px tall with a subtle bezel, and text fields should show an inset top shadow.

- [ ] **Step 7: Commit**

```bash
git add src/components/ui/button.tsx src/components/ui/input.tsx src/components/
git commit -m "feat: mac bezel button and inset text field"
```

---

### Task 5: Menu surfaces

`dropdown-menu`, `context-menu`, `select`, and `popover` share one visual language on macOS: a translucent panel with a 10px radius and full-width accent highlight.

**Files:**
- Modify: `src/components/ui/dropdown-menu.tsx`
- Modify: `src/components/ui/context-menu.tsx`
- Modify: `src/components/ui/select.tsx`
- Modify: `src/components/ui/popover.tsx`

**Interfaces:**
- Consumes: radii tokens from Task 2. No API changes — these are className-only edits, so no call site moves.

- [ ] **Step 1: Apply the shared panel treatment**

In each of the four files, find the content/panel element (the one currently carrying `rounded-md border bg-popover p-1 shadow-md` or similar) and replace those classes with:

```
rounded-popover border border-border/60 bg-popover/95 backdrop-blur-xl p-1 shadow-[0_10px_32px_rgba(0,0,0,0.22)]
```

- [ ] **Step 2: Apply the shared item treatment**

In `dropdown-menu.tsx`, `context-menu.tsx`, and `select.tsx`, find the item element and replace its height, radius and focus classes with:

```
h-[22px] rounded-control-sm px-2 text-[13px] focus:bg-primary focus:text-primary-foreground data-[highlighted]:bg-primary data-[highlighted]:text-primary-foreground
```

macOS highlights the full item width in solid accent, not a tinted background — that is why this uses `bg-primary` rather than `bg-accent`.

- [ ] **Step 3: Hairline separators**

In the same three files, the separator element's `bg-border` becomes `bg-border/60`, and its vertical margin becomes `my-1`.

- [ ] **Step 4: Mac pop-up button trigger for Select**

In `select.tsx`, the trigger gets the accent chevron block. Replace the trigger's className with:

```
flex h-[var(--h-control)] w-full items-center justify-between rounded-control border border-border bg-background py-0 pl-2 pr-0 text-[13px] outline-none focus-visible:ring-ring/60 focus-visible:ring-[3px] disabled:opacity-40 dark:bg-white/8 [&>svg]:ml-2 [&>svg]:h-full [&>svg]:w-5 [&>svg]:shrink-0 [&>svg]:rounded-r-control [&>svg]:bg-primary [&>svg]:p-1 [&>svg]:text-primary-foreground
```

- [ ] **Step 5: Verify**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass. `QueryOptionsPopover.test.tsx`, `ContainerActionMenu.test.tsx` and `SaveQueryPopover` cover these; all query by role or text.

- [ ] **Step 6: Manual check**

Run `npm run tauri dev`. Open the connection switcher dropdown and right-click a container in the tree. Both panels should be translucent with a 10px radius, and hovering an item should fill its full width with the system accent.

- [ ] **Step 7: Commit**

```bash
git add src/components/ui/dropdown-menu.tsx src/components/ui/context-menu.tsx src/components/ui/select.tsx src/components/ui/popover.tsx
git commit -m "feat: mac menu surfaces with vibrancy and accent highlight"
```

---

### Task 6: Remaining primitives

**Files:**
- Modify: `src/components/ui/tabs.tsx`
- Modify: `src/components/ui/scroll-area.tsx`
- Modify: `src/components/ui/tooltip.tsx`
- Modify: `src/components/ui/dialog.tsx`
- Modify: `src/components/ui/badge.tsx`
- Modify: `src/components/ui/separator.tsx`
- Modify: `src/components/ui/sonner.tsx`

**Interfaces:**
- Consumes: radii tokens from Task 2. No API changes.

- [ ] **Step 1: Segmented control tabs**

In `tabs.tsx`, the list element becomes:

```
inline-flex h-[var(--h-control)] items-center justify-center rounded-control bg-black/8 p-[2px] dark:bg-white/8
```

and the trigger element becomes:

```
inline-flex h-full flex-1 items-center justify-center gap-1.5 rounded-[4px] px-3 text-[13px] font-medium text-foreground/70 transition-colors data-[state=active]:bg-card data-[state=active]:text-foreground data-[state=active]:shadow-[0_1px_2px_rgba(0,0,0,0.14)] disabled:opacity-40
```

- [ ] **Step 2: Overlay scrollbars**

In `scroll-area.tsx`, the scrollbar element becomes:

```
flex touch-none select-none opacity-0 transition-opacity duration-200 hover:opacity-100 data-[state=visible]:opacity-100 p-0.5
```

and the thumb becomes:

```
relative flex-1 rounded-full bg-foreground/35
```

- [ ] **Step 3: Tooltip timing and shape**

In `tooltip.tsx`, the content element's `rounded-md` becomes `rounded-control-sm`, its text size becomes `text-[11px]`, and its padding becomes `px-2 py-1`.

Then in `src/components/layout/AppLayout.tsx:130`, change `<TooltipProvider delayDuration={300}>` to `<TooltipProvider delayDuration={1000}>`. macOS tooltips are far slower than the web default; 300ms reads as twitchy.

- [ ] **Step 4: Sheet-radius dialog**

In `dialog.tsx`, the content element's `rounded-lg` (or `rounded-md`) becomes `rounded-sheet`, and its shadow becomes `shadow-[0_24px_64px_rgba(0,0,0,0.4)]`. The overlay's background becomes `bg-black/25`.

- [ ] **Step 5: Badge, separator, toaster**

In `badge.tsx`, `rounded-md` becomes `rounded-control-sm` and the text size becomes `text-[11px]`.
In `separator.tsx`, `bg-border` becomes `bg-border/60`.
In `sonner.tsx`, add `toastOptions={{ classNames: { toast: "rounded-sheet backdrop-blur-xl" } }}` to the `Toaster` element if it does not already set `toastOptions`; if it does, merge the two classNames.

- [ ] **Step 6: Verify**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass.

- [ ] **Step 7: Manual check**

Run `npm run tauri dev`. Check the results-panel tabs render as a segmented control, that scrollbars fade in on hover only, and that a dialog has a visibly rounder corner than a button.

- [ ] **Step 8: Commit**

```bash
git add src/components/ui/ src/components/layout/AppLayout.tsx
git commit -m "feat: segmented tabs, overlay scrollbars, mac sheet and tooltip metrics"
```

---

### Task 7: Unified toolbar

Removes the `h-11` header and rebuilds it as a native toolbar that clears the traffic lights. The brand orb and version move out — Task 9 rehomes them.

**Files:**
- Modify: `src/components/layout/AppLayout.tsx:125-190`

**Interfaces:**
- Consumes: `--h-toolbar` and `--traffic-light-inset` from Task 2; the overlay titlebar from Task 3.
- Produces: nothing consumed downstream.

- [ ] **Step 1: Replace the header block**

In `AppLayout.tsx`, replace the entire `{/* Header */}` div (lines 133-170) with:

```tsx
        {/* Toolbar. On macOS the traffic lights float over the left edge, so
            the content is inset past them. */}
        <div
          data-tauri-drag-region
          className="flex h-[var(--h-toolbar)] shrink-0 items-center gap-2 border-b border-border/60 bg-card/40 pl-2 pr-2 backdrop-blur-xl"
        >
          <ConnectionSwitcher />

          <div className="ml-auto flex items-center gap-1">
            <AppearanceMenu />
          </div>
        </div>
```

`AppearanceMenu` is built in Task 10. Until then, temporarily keep the existing theme-toggle `Tooltip`/`Button` block in that slot so the app stays runnable between tasks, and replace it in Task 10.

- [ ] **Step 2: Inset past the traffic lights**

The inset cannot be a Tailwind `data-[platform=macos]:` variant — that variant reads the attribute on the *same* element, but Task 1 sets `data-platform` on `<html>`, and Tailwind cannot select an ancestor. Add a plain CSS rule at the bottom of `src/index.css`:

```css
[data-platform="macos"] [data-tauri-drag-region] {
  padding-left: var(--traffic-light-inset);
}
```

- [ ] **Step 3: Keep the drag region working**

Interactive children inside a drag region swallow their own clicks on some Tauri versions unless they opt out. Verify by clicking the connection switcher — if it does not open, add `data-tauri-drag-region="false"` to the `ConnectionSwitcher` trigger button and the actions wrapper.

- [ ] **Step 4: Verify**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass.

- [ ] **Step 5: Manual check — this is the task most likely to ship broken**

Run `npm run tauri dev` and confirm all four:
1. Traffic lights do not overlap the connection switcher.
2. Dragging empty toolbar space moves the window.
3. Clicking the connection switcher opens the dropdown.
4. Double-clicking empty toolbar space zooms the window (standard macOS behavior).

- [ ] **Step 6: Commit**

```bash
git add src/components/layout/AppLayout.tsx src/index.css
git commit -m "feat: unified toolbar replacing the app header bar"
```

---

### Task 8: Sidebar surface and selection

**Files:**
- Modify: `src/components/layout/Sidebar.tsx`
- Modify: `src/components/explorer/DatabaseTree.tsx`
- Modify: `src/components/layout/AppLayout.tsx:20-32` (resize handle)

**Interfaces:**
- Consumes: `--sidebar*` tokens from Task 2; vibrancy from Task 3.

- [ ] **Step 1: Make the sidebar sit on the vibrancy**

In `Sidebar.tsx`, the root element's background becomes `bg-sidebar` and any `backdrop-blur` on it is removed — the material comes from the native layer beneath, and a second blur on top muddies it.

- [ ] **Step 2: Selection pill**

In `DatabaseTree.tsx` and `Sidebar.tsx`, find the selected-row styling. Replace whatever bordered/card treatment is there with the mac source-list pill:

```
rounded-control px-2 h-[26px] data-[selected=true]:bg-sidebar-accent data-[selected=true]:text-sidebar-accent-foreground
```

Rows must be full-width within an `mx-2` container so the pill insets from the sidebar edge rather than bleeding to it.

- [ ] **Step 3: De-brand the resize handle**

In `AppLayout.tsx`, the `ResizeHandle` currently uses `cosmic-cyan` for its hover, active and grip states — a chrome surface, so the brand boundary forbids it and Task 11 will fail on it. Replace the component body with:

```tsx
function ResizeHandle({ id }: { id?: string }) {
  return (
    <Separator
      id={id}
      className="group relative flex w-[6px] items-center justify-center bg-transparent"
    >
      <div className="absolute inset-y-0 left-1/2 w-[1px] -translate-x-1/2 bg-border transition-colors group-hover:bg-primary group-data-[resize-handle-active]:bg-primary" />
    </Separator>
  );
}
```

The `GripVertical` icon is dropped — macOS split views show a hairline, not a grip — so remove it from the `lucide-react` import if nothing else in the file uses it.

- [ ] **Step 4: Verify**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass. `Sidebar.test.tsx` queries by text and role.

- [ ] **Step 5: Manual check**

Run `npm run tauri dev`. The sidebar should show the desktop wallpaper faintly through it, and a selected tree row should be an inset accent pill.

- [ ] **Step 6: Commit**

```bash
git add src/components/layout/Sidebar.tsx src/components/explorer/DatabaseTree.tsx src/components/layout/AppLayout.tsx
git commit -m "feat: vibrancy sidebar with mac source-list selection"
```

---

### Task 9: Status bar

Rehomes the brand orb and version string displaced by Task 7. This is where the brand is explicitly *allowed* to live.

**Files:**
- Modify: `src/components/layout/StatusBar.tsx:13-15`

**Interfaces:**
- Consumes: `.bg-cosmic-gradient` preserved in Task 2 Step 2.

- [ ] **Step 1: Add the brand lockup**

In `StatusBar.tsx`, insert this as the first child of the left-hand `<div className="flex min-w-0 items-center gap-3">`:

```tsx
        <div className="flex shrink-0 items-center gap-1.5">
          <div className="relative h-3.5 w-3.5 shrink-0 overflow-hidden rounded-[4px]">
            <div className="absolute inset-0 bg-cosmic-gradient opacity-90" />
            <img src="/app-icon.svg" alt="" className="relative h-full w-full" />
          </div>
          <span className="font-medium text-foreground/70">Cosmonaut</span>
          <span className="font-mono opacity-50">v0.1</span>
        </div>
        <span className="text-border">|</span>
```

`alt=""` is correct here — the adjacent text already names the app, so an alt string would make screen readers announce it twice.

- [ ] **Step 2: Verify**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass. `StatusBar.test.tsx` asserts on connection name and result stats, both untouched.

- [ ] **Step 3: Manual check**

Run `npm run tauri dev`. The status bar reads: orb, "Cosmonaut v0.1", separator, connection name on the left; query stats on the right.

- [ ] **Step 4: Commit**

```bash
git add src/components/layout/StatusBar.tsx
git commit -m "feat: brand lockup in the status bar"
```

---

### Task 10: Appearance model

Switches the default to following System Settings and moves the override out of the toolbar into a menu.

**Files:**
- Modify: `src/App.tsx:8`
- Create: `src/components/layout/AppearanceMenu.tsx`
- Create: `src/components/layout/AppearanceMenu.test.tsx`
- Modify: `src/components/layout/AppLayout.tsx` (mount it, drop the toggle)
- Modify: `src/test/setup.ts`

**Interfaces:**
- Consumes: `next-themes`.
- Produces: `AppearanceMenu` — a default-exported-free named export, no props.

- [ ] **Step 1: Widen the next-themes test mock**

`src/test/setup.ts` currently hardcodes `useTheme` to return a fixed dark theme with a throwaway `setTheme`, so no test can observe a theme change. Replace that mock block with one backed by a mutable value:

```ts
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
```

Note the default is now `"system"`, matching Step 3. Any existing test that depended on `theme === "dark"` will surface here — check `npm test` after this step and before writing new code.

- [ ] **Step 2: Write the failing test**

Create `src/components/layout/AppearanceMenu.test.tsx`:

```tsx
import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { describe, expect, it } from "vitest";
import { AppearanceMenu } from "./AppearanceMenu";
import { setThemeMock } from "@/test/setup";

describe("AppearanceMenu", () => {
  it("offers light, dark and system", async () => {
    render(<AppearanceMenu />);
    await userEvent.click(screen.getByRole("button", { name: /appearance/i }));

    expect(screen.getByRole("menuitemradio", { name: "Light" })).toBeInTheDocument();
    expect(screen.getByRole("menuitemradio", { name: "Dark" })).toBeInTheDocument();
    expect(screen.getByRole("menuitemradio", { name: "System" })).toBeInTheDocument();
  });

  it("sets the theme when an option is chosen", async () => {
    render(<AppearanceMenu />);
    await userEvent.click(screen.getByRole("button", { name: /appearance/i }));
    await userEvent.click(screen.getByRole("menuitemradio", { name: "Light" }));

    expect(setThemeMock).toHaveBeenCalledWith("light");
  });
});
```

- [ ] **Step 3: Run test to verify it fails**

Run: `npx vitest run src/components/layout/AppearanceMenu.test.tsx`
Expected: FAIL — `Failed to resolve import "./AppearanceMenu"`.

- [ ] **Step 4: Write the component**

Create `src/components/layout/AppearanceMenu.tsx`:

```tsx
import { Monitor, Moon, Sun } from "lucide-react";
import { useTheme } from "next-themes";
import { Button } from "@/components/ui/button";
import {
  DropdownMenu,
  DropdownMenuContent,
  DropdownMenuRadioGroup,
  DropdownMenuRadioItem,
  DropdownMenuTrigger,
} from "@/components/ui/dropdown-menu";

export function AppearanceMenu() {
  const { theme, resolvedTheme, setTheme } = useTheme();
  const isDark = resolvedTheme !== "light";

  return (
    <DropdownMenu>
      <DropdownMenuTrigger asChild>
        <Button variant="ghost" size="icon" aria-label="Appearance">
          {isDark ? <Moon /> : <Sun />}
        </Button>
      </DropdownMenuTrigger>
      <DropdownMenuContent align="end" className="w-40">
        <DropdownMenuRadioGroup value={theme ?? "system"} onValueChange={setTheme}>
          <DropdownMenuRadioItem value="light">
            <Sun className="mr-2" />
            Light
          </DropdownMenuRadioItem>
          <DropdownMenuRadioItem value="dark">
            <Moon className="mr-2" />
            Dark
          </DropdownMenuRadioItem>
          <DropdownMenuRadioItem value="system">
            <Monitor className="mr-2" />
            System
          </DropdownMenuRadioItem>
        </DropdownMenuRadioGroup>
      </DropdownMenuContent>
    </DropdownMenu>
  );
}
```

If `DropdownMenuRadioGroup` or `DropdownMenuRadioItem` are not exported from `src/components/ui/dropdown-menu.tsx`, add them following the existing export pattern in that file — they wrap `DropdownMenu.RadioGroup` and `DropdownMenu.RadioItem` from `radix-ui`. The radio item needs the same item classes applied in Task 5 Step 2.

- [ ] **Step 5: Run test to verify it passes**

Run: `npx vitest run src/components/layout/AppearanceMenu.test.tsx`
Expected: PASS, 2 tests.

- [ ] **Step 6: Follow the system by default**

In `src/App.tsx`, change the provider to:

```tsx
    <ThemeProvider attribute="class" defaultTheme="system" enableSystem>
```

- [ ] **Step 7: Mount it and delete the old toggle**

In `AppLayout.tsx`, import `AppearanceMenu` and replace the temporary theme-toggle block left in place by Task 7 Step 1 with `<AppearanceMenu />`. Remove `useTheme`, `Moon`, `Sun`, and the now-unused `Tooltip` imports if nothing else in the file uses them.

- [ ] **Step 8: Verify**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass.

- [ ] **Step 9: Manual check**

Run `npm run tauri dev`. Change System Settings → Appearance between Light and Dark with the app open and on "System" — the app must follow within a second. Then pick Dark explicitly and confirm it stops following.

- [ ] **Step 10: Commit**

```bash
git add src/App.tsx src/components/layout/AppearanceMenu.tsx src/components/layout/AppearanceMenu.test.tsx src/components/layout/AppLayout.tsx src/components/ui/dropdown-menu.tsx src/test/setup.ts
git commit -m "feat: follow system appearance with an explicit override"
```

---

### Task 11: Brand boundary enforcement

A source scan that fails if `cosmic-*` appears in a chrome component. Without this the boundary erodes on the next feature.

**Files:**
- Create: `src/lib/brandBoundary.test.ts`

**Interfaces:**
- Consumes: nothing. Reads component source from disk.

- [ ] **Step 1: Write the failing test**

Create `src/lib/brandBoundary.test.ts`:

```ts
import { readFileSync, readdirSync } from "node:fs";
import path from "node:path";
import { describe, expect, it } from "vitest";

/**
 * The cosmic palette is the product brand. After the native-macOS pass it is
 * confined to data surfaces — charts, cost badges, status dots, the brand orb.
 * Chrome uses the system accent so the app matches whatever the user picked in
 * System Settings.
 *
 * Files listed here are data surfaces and may use `cosmic-*`. Everything else
 * may not. When a file graduates to native styling, delete its entry — do not
 * add entries to make a failure go away.
 */
const DATA_SURFACES = new Set([
  "components/layout/StatusBar.tsx",
  "components/results/ResultsPanel.tsx",
  "components/results/ResultsTable.tsx",
  "components/results/ExplainPlanPanel.tsx",
  "components/results/IndexAdvisorPanel.tsx",
  "components/results/InsightsDashboardPanel.tsx",
  "components/dialogs/UsageMetricsDialog.tsx",
  "components/dialogs/DatabaseConfigurationDialog.tsx",
  "components/dialogs/ContainerActionsDialog.tsx",
  "components/dialogs/ContainerActionMenu.tsx",
  "components/dialogs/ImportOutcome.tsx",
  "components/connection/ConnectionList.tsx",
  "components/editor/QueryToolbar.tsx",
  "components/editor/SaveQueryPopover.tsx",
  "components/explorer/DatabaseTree.tsx",
  "components/layout/MainPanel.tsx",
]);

const SRC = path.resolve(__dirname, "..");

function walk(dir: string): string[] {
  return readdirSync(dir, { withFileTypes: true }).flatMap((entry) => {
    const full = path.join(dir, entry.name);
    if (entry.isDirectory()) return walk(full);
    if (!/\.tsx?$/.test(entry.name) || /\.test\.tsx?$/.test(entry.name)) return [];
    return [full];
  });
}

describe("brand boundary", () => {
  it("keeps cosmic-* out of chrome components", () => {
    const offenders = walk(path.join(SRC, "components"))
      .filter((file) => /cosmic-/.test(readFileSync(file, "utf8")))
      .map((file) => path.relative(SRC, file).split(path.sep).join("/"))
      .filter((rel) => !DATA_SURFACES.has(rel));

    expect(offenders).toEqual([]);
  });

  it("has no stale allowlist entries", () => {
    const stale = [...DATA_SURFACES].filter(
      (rel) => !/cosmic-/.test(readFileSync(path.join(SRC, rel), "utf8")),
    );

    expect(stale).toEqual([]);
  });
});
```

- [ ] **Step 2: Run it**

Run: `npx vitest run src/lib/brandBoundary.test.ts`

The first test should PASS if Tasks 7 and 8 removed `cosmic-` from `AppLayout.tsx`; if it fails naming `components/layout/AppLayout.tsx`, go back and finish de-branding the resize handle and the old header remnants — do not add it to the allowlist.

The second test will likely FAIL naming files whose cosmic usage was incidentally removed. For each: delete it from `DATA_SURFACES`. This test exists so the allowlist shrinks over time instead of quietly outliving its entries.

- [ ] **Step 3: Verify the whole suite**

Run: `npx tsc --noEmit && npm test && npx biome check .`
Expected: all pass.

- [ ] **Step 4: Commit**

```bash
git add src/lib/brandBoundary.test.ts
git commit -m "test: enforce the cosmic brand boundary"
```

---

### Task 12: Calibration pass

The metric tokens are calibrated from observation, not from a published table. This task is where they get corrected against reality. It is real work, not a formality.

**Files:**
- Modify: `src/styles/tokens.css` (expected)
- Modify: `src/main.tsx` (drop Inter)
- Modify: `package.json`

- [ ] **Step 1: Drop the Inter fallback**

Now that the system stack is confirmed rendering, remove the four `@fontsource/inter/*.css` imports from `src/main.tsx` and run `npm uninstall @fontsource/inter`.

If any text regresses noticeably on Windows or Linux, stop and keep Inter as the non-mac fallback via `[data-platform]` instead — but do not keep it on macOS, where it displaces SF.

- [ ] **Step 2: Screenshot side by side**

Run `npm run tauri dev`. Open a native macOS app with comparable chrome — Finder, or a database client if one is installed — at the same window size on the same display.

Capture both and compare, in this order:
1. Toolbar height and where the traffic lights sit vertically within it.
2. Button height and corner radius against a native push button.
3. Sidebar row height and selection-pill inset.
4. Menu item height and highlight inset.
5. Font size and weight of body text.

- [ ] **Step 3: Adjust the tokens**

For each mismatch, change the value in `src/styles/tokens.css` only. If a fix requires touching a component instead of a token, that means the component hardcodes something it should not — move the value into a token.

Record what changed and why in the commit message; the next person will want to know these numbers were measured rather than guessed.

- [ ] **Step 4: Check both appearances and all platforms**

Confirm in light and dark, and with at least two different System Settings accent colours (accent is no longer hardcoded, so a colour that clashes is now a real possibility).

Then run `npm run build` and confirm the non-mac fallback: temporarily set `data-platform="windows"` on `<html>` via devtools and check the sidebar goes solid rather than transparent-over-nothing.

- [ ] **Step 5: Full verification**

Run:
```bash
npx tsc --noEmit && npm test && npm run build && npx biome check .
cargo test --manifest-path src-tauri/Cargo.toml
cargo clippy --manifest-path src-tauri/Cargo.toml --all-targets -- -D warnings
```
Expected: all green. Rust suite still 313 passed.

- [ ] **Step 6: Commit**

```bash
git add src/styles/tokens.css src/main.tsx package.json package-lock.json
git commit -m "fix: calibrate control metrics against native macOS apps"
```

---

## Follow-up, explicitly out of scope

Per the spec, these inherit the new tokens but get a dedicated sweep later:
feature dialogs, `ResultsTable` row metrics, the Monaco editor theme, and the
ExplainPlan / IndexAdvisor / Insights panels.

One more item, surfaced during planning: an earlier UI plan, since deleted, pushed
further into the cosmic brand and is the reverse of shipped behavior.
