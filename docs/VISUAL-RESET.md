# Visual reset measurement and provenance matrix

Owner acceptance blocker `ZEN-VISUAL-RESET-1227`. Upstream source inspected at official `zen-browser/desktop` commit `05e2b84a651c98e16c7e5d574d32bd69c0efd009`. This file records independently implemented geometry/behavior facts, not copied upstream assets or code. Candidate implementation remains original Rust/GPUI.

| Surface | Upstream source fact / rendered target | Candidate correction |
|---|---|---|
| Theme base | `zen-theme.css`: border radius 7px, toolbar 38px Linux (34px in single-toolbar topbar), button radius 6px, neutral canvas light `rgb(235,235,235)` / dark `#1b1b1b`, transparent themed toolbar | semantic neutral base/raised/input/seam tokens in `zen-ui/src/design.rs`; no green/purple rail slabs |
| Browser content | `zen-browser-container.css`: inset page container, separation gap, soft shadow, native inner radius, transparent-browser color distinct from page | inset rounded content surface inside unified chrome; warning remains outside/above it and fully legible |
| Single toolbar | Valid 1.28b runtime measurement: rail navigation controls occupy the left 186px; the URL field occupies the adjacent top strip over the content area rather than a legacy toolbar duplicated above the rail. `vertical-tabs-topbar.inc.css`/`zen-omnibox.css` describe the compact topbar/omnibox geometry | default integrated layout now places rail navigation in the rail, a host pill below it, and the editable URL field plus restrained window/page controls in the adjacent content-width top strip; expanded horizontal toolbar remains an explicit optional layout |
| Rail geometry | expanded toolbox min width 163px plus padding; owner-observed normal rendered rail approximately 186px at 1200×820; collapsed cap 62px (`compact-mode/sidebar.inc.css`) | default rail target 186px, resizable bounded approximately 168–320px; compact rail 60–62px |
| Tabs | `vertical-tabs.css`: toolbox padding 5px Linux, tab radius 8–14px family, pinned separator hairline, tab metadata active/hover states, min compact height 24px | essentials grid, pinned hairline, normal rows with title + origin subtitle, close on hover, restrained active tint, full-title tooltip |
| Omnibox | `zen-omnibox.css`: URL container 48px with 4px padding, internal radius 8/15px states, row results 45px | integrated 36–48px input depending density/layout, clear focus/error state, restrained results geometry |
| Workspaces | `zen-workspaces.css`: compact 30px picker, inactive grayscale/opacity, active full color, indicator 38/44px; creation form uses in-sidebar editable name/icon surface, low-alpha inputs | visible workspace label/icon/color, real create/edit/cancel dialog, stable persisted values |
| Compact mode | `compact-mode/sidebar.inc.css`: 62px collapsed cap, floating overlay insets, 150/250ms transitions | bounded overlay reveal without relayout; reduced motion collapses transitions |
| Glance | `zen-glance.css`: large centered rounded preview around 80% area, separate backdrop, vertical compact controls, 150ms opacity | centered broad overlay with balanced margins/radius and compact close/expand controls |
| Split view | `zen-split-view.css`: row/column separation token, active 2px themed outline, transparent unobtrusive splitters, no redundant full pane chrome | remove permanent duplicated pane header bars except compact contextual controls; clear active outline/divider |
| Settings | `zen-settings-window.css`: dedicated preferences surface minimum about 760×440, 208px left rail, bounded dialogs, 28/34px controls, radius 8/10 | replace right drawer with centered native settings window/page, searchable categories and only supported controls |
| Safety warning | Owner requirement: genuine unsandboxed/fail-closed warning must remain visible and legible | concise always-visible first line plus expandable complete details; never removed for visual similarity |

## Upstream runtime capture status

A fresh upstream 1.28b process was launched in a user/network namespace with loopback-only networking against synthetic local fixtures. The first automated attempt opened an unintended upstream “Little Zen” window state and a second partially composited problem window; those captures are retained only as failed-method evidence in `/tmp/zen-upstream-visual` and are **not** used as valid design references. The invalid prior `upstream-settings-appearance-light.png` is explicitly excluded.

Valid replacement captures in `docs/evidence/visual-reset-1227/`:

| Capture | Provenance and use |
|---|---|
| `upstream-normal-1200x820.png` | upstream 1.28b normal full window, one selected `Northstar Dashboard` tab, loopback synthetic dashboard, exact 1200×820. The isolated user namespace produces upstream's own bottom sandbox warning; this is disclosed and not copied as normal chrome styling. |
| `upstream-settings-window-760x780.png` | genuine dedicated upstream Settings window measured at 760×780 with a 208px left rail. It replaces the invalid black-rectangle fixture capture. |
| `candidate-normal-dark-1200x820.png` | final exact candidate same fixture/viewport in dark mode with the mandatory unsandboxed warning retained. |
| `candidate-normal-light-1200x820.png` | final exact candidate same fixture/viewport in light mode. |
| `candidate-normal-dark-900x680.png` / `candidate-normal-dark-1440x960.png` | final exact candidate responsive normal captures. |
| `candidate-edge-dark-320x240.png` / `candidate-edge-dark-600x480.png` / `candidate-edge-menu-dark-320x240.png` | final exact candidate extreme-size captures; compact rail, visible close control, clamped/scrollable compact browser menu and wrapped safety summary. |
| `candidate-split-active-controls-dark-1200x820.png` / `candidate-split-light-1200x820.png` | final exact candidate two-pane split in dark/light; only the active pane carries the compact contextual pill. |
| `candidate-home-dark-1200x820.png` | final exact native home with real seeded local bookmarks/history. |
| `candidate-library-220-dark-1200x820.png` / `candidate-library-filter-dark-1200x820.png` | final exact typed library seeded with 220 bookmarks/230 history entries, including deterministic filter evidence. |
| `candidate-settings-dark-1200x820.png` / `candidate-settings-search-dark-1200x820.png` | final exact dedicated settings surface and focused search/filter. |
| `candidate-reader-dark-1200x820.png` | final exact bounded local structured reader on the loopback article fixture. |
| `candidate-error-dark-1200x820.png` | final exact unstyled loopback 404 in dark mode; user-origin canvas fallback keeps light text readable on RGB(28,27,34). |
| `candidate-glance-dark-1200x820.png` | final exact broad centered Glance overlay with dimmed backing and compact controls. |
| `candidate-edge-light-320x240.png` / `candidate-edge-light-600x480.png` | final exact light extreme-size captures matching the dark edge coverage. |
| `side-by-side-normal-dark-1200x820.png` / `side-by-side-normal-light-1200x820.png` / compatibility alias `side-by-side-normal-1200x820.png` | composed same-scale comparisons; independent full-size PNGs remain authoritative. |
| `edge-visual-flow.mp4` | 62-second real-time controlled exact-binary regression flow covering the keyboard focus-routing fix, normal web typing after Ctrl+L navigation, and the compact HideBoth hover reveal without duplicated navigation controls. |

Measured normal-window rail boundary is x=186 in both upstream and candidate at 1200×820. Upstream's content-adjacent top strip measures approximately 45–46px including its inset/padding; candidate uses a 42px integrated strip plus the separate 30px safety warning. The warning is a deliberate safety deviation and is never hidden to improve similarity.

## Candidate visual acceptance checks

- rail width target 186±5 logical px in expanded default at 1200×820, compact 62±2px;
- content inset/separation visually matched within 2–3px where GPUI permits;
- warning text never clipped at 900×680, 1200×820, 1440×960 or narrow width;
- same synthetic dashboard/article/search pages and matched tab/workspace counts in upstream/candidate comparisons;
- screenshots inspected at native full size for blank panels, stale titles, black rectangles, hover leakage and illegible contrast;
- exact final release SHA `ba490950f4abe010cfdcee9df981732c65b4964a704ab5b9ee76146a01f71a6e` recorded with captures.

## Bounded edge/visual gate corrections

`ZEN-SOURCE-VISUAL-EDGE-GATE-1227` references line numbers from the pre-reset source; those exact line numbers are stale, but the underlying edge cases were audited against the current implementation. Corrections made after the first visual-reset candidate:

- Below 520px viewport width the normal rail adaptively uses the 62px icon-only compact geometry instead of consuming half the window; compact rows and the New Tab control clip cleanly rather than leaking text into content.
- The integrated toolbar reserves space dynamically. At narrow widths optional page actions and minimize/maximize controls are omitted from that strip while the close control remains visible; the collapsed rail keeps a visible browser-menu button and the menu itself is height-clamped/scrollable.
- Split-view pane controls are contextual to the active pane only. Inactive panes no longer carry repeated permanent title/action pills.
- Library, Reader, settings, workspace and confirmation dialogs use viewport-derived width/height floors instead of fixed minimums that could overflow 320×240 or 600×480. Settings reduces its left rail at narrow widths while preserving searchable categories.
- The safety warning uses a two-line compact summary below 520px and a taller expanded details strip there; the summary/details toggle remains visible and the content rectangle is recomputed. The warning is never hidden.
- Duplicate window-close controls were removed from the rail navigation row; window controls remain in the integrated toolbar.

Exact release evidence and benchmark rows below are refreshed only after the final binary hash is known; older captures remain historical and are not used as final proof.

## Owner-audit visual verification

`OWNER-FULL-AUDIT-ZEN-1227-1751` recaptured every candidate image above from exact release sha256 `ba490950f4abe010cfdcee9df981732c65b4964a704ab5b9ee76146a01f71a6e`. Measured results: expanded rail boundary x=186 upstream and candidate; dark rail RGB upstream `(19,19,19)` vs candidate `(20,20,20)`; dark active row `(50,50,50)` vs `(52,52,52)`; light rail `(233,233,233)` exact; light active row `(250,250,250)` exact. The unstyled dark 404 canvas is now RGB `(28,27,34)` with readable light text. Glance backing is dimmed while the center remains painted. The 320×240 warning remains a painted two-line strip.

`before-owner-1751-*.png` files preserve starting f28 captures for before/after review. `scripts/check-visual-evidence.py` passes all final exact-size, color, warning, split, Glance and error-canvas checks. This remains upstream-informed geometry, not pixel-perfect upstream parity: font rasterization, animations, mods/gradient system, favicon behavior and some density/polish remain PARTIAL.
