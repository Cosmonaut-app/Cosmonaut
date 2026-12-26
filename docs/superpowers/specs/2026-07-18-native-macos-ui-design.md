# Native macOS UI — Design

Date: 2026-07-18
Status: **implemented and shipped** (2026-07-19). Kept as the design record for
why the app looks the way it does; it is no longer a work item.
Scope: foundation + chrome. Feature dialogs and panels are a later pass.

## Goal

Make Cosmonaut read as a native macOS application. The current UI is a
"cosmic/terminal" web brand: `#090b10` base, 56px grid overlay, two glow blobs,
Space Grotesk headings, a hardcoded accent, and a stock titlebar with a second
app header bar below it. That last item — double chrome — is the loudest
non-native tell.

The brand is not deleted. It retreats from the chrome into the data surfaces.

## Decisions

| Decision | Choice |
|---|---|
| Component library | Keep `radix-ui` + shadcn wrappers |
| Direction | Native shell; brand accents survive in data surfaces only |
| Platforms | Mac-first; Windows/Linux degrade via one CSS branch |
| Chrome | Unified toolbar + bottom status bar |
| Appearance | Follows system by default, with an explicit override |
| Scope | Foundation, chrome, and the 15 `components/ui` primitives |

### Why keep Radix

Radix primitives are headless. They already do what AppKit does — accessibility,
keyboard navigation, focus trapping, portal and collision handling. There is no
credible "native macOS React kit" to swap to; every candidate is a restyle job
with worse a11y. The gap here is tokens and window chrome, not components.

### The conflict this supersedes

An earlier UI plan, since deleted, pushed *further into* the cosmic brand:
bundle Space Grotesk, add a second glow blob, align gradient stops to the
marketing SPA. It is the reverse of this spec, which replaces it.

## Architecture

```
src-tauri/src/window.rs      NEW — mac window setup (vibrancy, traffic-light inset)
src-tauri/src/lib.rs         calls window::configure() in the setup hook
src-tauri/tauri.conf.json    titleBarStyle: Overlay, transparent
src/styles/tokens.css        NEW — extracted from index.css, platform-tiered
src/index.css                imports tokens; keeps @layer base only
src/lib/platform.ts          NEW — sets data-platform on <html> at boot
src/components/ui/*          cva variants retargeted to mac metrics
src/components/layout/*      AppLayout toolbar, Sidebar vibrancy, StatusBar
```

`window.rs` is `#[cfg(target_os = "macos")]` with a no-op fallback for other
targets. That is the only Rust branch. Everything else branches in CSS off the
`data-platform` attribute, so there is exactly one place per language where
platform divergence lives.

## Token layer

### Radii

One `--radius: 0.5rem` cannot express mac's control-versus-container
distinction. Replace with a tier:

| Token | Value | Applies to |
|---|---|---|
| `--radius-control-sm` | 5px | inputs, small buttons, badges |
| `--radius-control` | 6px | buttons, selects, sidebar pills |
| `--radius-popover` | 10px | popovers, dropdowns, context menus |
| `--radius-sheet` | 12px | dialogs |

### Control metrics

`sm` 20px · `default` 28px · `lg` 32px, replacing today's 32/36/40.

This ratifies what the code already does by hand: `button.tsx` defaults to
`h-9` (36px) but `AppLayout` overrides to `h-7`/`h-6` at nearly every call site.
Those overrides get deleted rather than accumulate.

### Typography

- Body and headings both: `system-ui, -apple-system`.
- Space Grotesk dropped; uninstall `@fontsource/space-grotesk`.
- Base size stays 13px — already correct for macOS.
- Code stays JetBrains Mono. SF Mono is not licensed for bundling and the
  `ui-monospace` fallback is inconsistent across the other targets.

### Accent

`--primary` becomes the CSS `AccentColor` system keyword with `#49a8f4` as
fallback, so the app picks up the user's System Settings accent. Selection and
focus rings follow it.

### Surfaces

Dark: window `#1e1e1e`, controls `#2d2d2d`, sidebar transparent over vibrancy.
The `#090b10` base, the 56px grid overlay, and both glow blobs are deleted.

Light mode gets designed to real parity with dark. It is currently stock shadcn
neutral while dark is fully art-directed; native means both matter.

### Metric calibration

The pixel values above are calibrated from observing macOS applications, not
read from a published table — Apple documents most control metrics in points
with layout-dependent behavior. The first implementation pass is therefore a
calibration pass: run the app beside a native application, screenshot, and
adjust. This is booked as real work, not assumed to land first try.

## Chrome

```
╭──────────────────────────────────────────────╮
│ ● ● ●   [● prod-cosmos ⌄]           ⚙ ◐ ?   │  unified toolbar
├───────────┬──────────────────────────────────┤
│ vibrancy  │                                  │
│ sidebar   │   editor / results               │
│           │                                  │
├───────────┴──────────────────────────────────┤
│ ◉ Cosmonaut v0.1        12 rows · 4.2 RU · 88ms │
╰──────────────────────────────────────────────╯
```

- Traffic lights inset into the toolbar; they consume roughly 78px on the left.
- Connection picker sits left, after the traffic lights. Actions sit right.
- Brand orb and version move down to `StatusBar.tsx`, which already exists.
- The `h-11` header bar in `AppLayout` is removed.

## Appearance

`next-themes` already supports `system`; make it the default. The toolbar's
direct light/dark toggle is replaced by a Light / Dark / System control in a
settings menu, which is where mac applications that offer this put it.

## Primitives

| Component | Change |
|---|---|
| `button` | sizes → 20/28/32px. `outline` becomes the mac bezel button (hairline border, faint top-down gradient, 1px shadow). That is the *default* mac button, so most call sites move to it and filled-accent is reserved for the single primary action per view |
| `input` | 28px, 5px radius, inset top shadow, accent focus ring |
| `select` | trigger gets the mac pop-up treatment: accent-filled chevron block on the right edge |
| `dropdown-menu`, `context-menu` | vibrancy background, 10px radius, ~22px items, full-width accent highlight inset 5px, hairline separators |
| `tabs` | segmented control — pill group, sliding selected segment |
| `scroll-area` | overlay scrollbars: hidden at rest, thin, no track |
| `tooltip` | 5px radius; delay raised to ~1s, since mac tooltips are far slower than the web default |
| `dialog` | 12px radius sheet |
| `badge`, `label`, `separator`, `popover`, `collapsible`, `sonner` | token-only |

## Brand boundary

`cosmic-` classes currently appear in 18 components, mixed across chrome and
data surfaces.

**Allowed:** chart series, RU and cost badges, query-stat values, connection
status dots, brand orb.

**Forbidden:** buttons, focus rings, selection, sidebar pill, links, tab
indicators, borders, backgrounds. These all move to `AccentColor` and system
grays.

The three in-scope files — `AppLayout`, `Sidebar`, `StatusBar` — are cleaned in
this pass. The other 15 keep their cosmic usage for now, which is consistent:
most of it already sits in data surfaces where it stays permanently.

A vitest test scans component source for `cosmic-` against a file allowlist.
This is enforcement rather than convention, so the boundary does not erode on
the next feature.

## Verification

- `cargo test`, `tsc --noEmit`, `npm run build`, `biome check`
- Existing vitest suite passes untouched. Verified safe: no test asserts a
  classname anywhere in the codebase.
- New brand-boundary test
- `data-platform` fallback renders a solid sidebar on non-mac
- Calibration pass: side-by-side screenshots against a native application

## Risks

1. **`macOSPrivateApi`.** Transparent window backgrounds require this flag, and
   it can put Mac App Store distribution at risk. The `window-vibrancy` crate
   wraps `NSVisualEffectView`, which is public API. Confirm whether vibrancy
   works without the private-API flag *before* depending on it. If it does not,
   that becomes a distribution decision, not a styling one.

2. **Overlay titlebar means we own the drag region.** Toolbar content needs
   `data-tauri-drag-region` handled correctly or the window stops being
   draggable — easy to ship broken, so it needs an explicit manual check.

## Out of scope

Feature dialogs, `ResultsTable` row metrics, the Monaco editor theme, and the
ExplainPlan / IndexAdvisor / Insights panels. These inherit the new tokens
automatically and get a dedicated sweep later.
