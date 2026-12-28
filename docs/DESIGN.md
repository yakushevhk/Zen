# Zen Rust design system

This is the browser chrome design implemented in native GPUI/Ely. It is inspired by Zen Browser's interaction model, but uses only original Rust code, Ely/Lucide primitives, and no upstream artwork or protected assets.

## Tokens

| Token | Dark | Light |
| --- | --- | --- |
| Window background (`bg`) | `#1b1b1b` | `#ebebeb` |
| Sunken sidebar (`sunken`) | `#0e0e0e` | `#ededed` |
| Surface/input (`surface`) | `#242424` | `#ffffff` |
| Overlay (`overlay`) | `#262626` | `#f7f7f7` |
| Hover layer (`hover`) | `#2c2c2c` | `#f1f1f1` |
| Active layer (`active`) | `#343434` | `#fafafa` |
| Hairline border (`border`) | `#353535` | `#d1d1d1` |
| Strong border (`border_strong`) | `#4a4a4a` | `#b8b8b8` |
| Foreground (`fg`) | `#f1f1f3` | `#19191c` |
| Muted foreground (`fg_muted`) | `#9d9da6` | `#66666e` |
| Subtle foreground (`fg_subtle`) | `#9898a1` | `#66666e` |
| Disabled foreground (`fg_disabled`) | `#5c5c64` | `#aaaab0` |
| Accent (`accent`) | `#cfcfd6` | `#28282d` |
| Accent hover (`accent_hover`) | `#e1e1e6` | `#3a3a40` |
| On accent (`on_accent`) | `#17171a` | `#ffffff` |
| Focus (`focus`) | `#9a9aa3` | `#6a6a72` |
| Link (`link`) | `#9db7d8` | `#315f91` |
| Tooltip (`tooltip_bg` / `tooltip_fg`) | `#303034` / `#f1f1f3` | `#28282d` / `#f5f5f6` |
| Warning text (`warning`) | `#e8b45e` | `#8a4f0a` |

These values mirror `crates/zen-ui/src/design.rs`. The subtle foreground and warning tokens
now meet WCAG 2.1 AA normal-text contrast (>= 4.5:1) on every chrome surface
in both themes; the `zen-ui` unit test `subtle_text_tokens_meet_wcag_aa_on_all_chrome_surfaces`
asserts the ratios.

Spacing uses the GPUI/Ely rem scale, corresponding to the required 4/8/12/16/24 px rhythm. Browser chrome radii are 6-10 px; web panes use an 8 px outer margin and rounded clipping. Normal body text is 13-14 px; icons are 16-18 px inside 30-36 px hit targets. Ely provides focus rings, disabled/hover/pressed states, tooltips, reduced-motion handling, and native text controls.

The explicit browser light/dark setting changes only browser chrome. It does not force a color-scheme inversion into web content. In `System` mode the engine may still receive the host color-scheme preference, matching normal browser behavior; sites remain responsible for their own rendering.

## Component coverage

| Area | Implementation |
| --- | --- |
| Window frame | GPUI client decorations, drag title strip, minimize/maximize/close, eight resize edges |
| Sidebar | 168-320 px drag-resizable, default 186 px, compact mode truly hides the rail and reveals it by hovering the 14 px edge sensor; scrolling tab list |
| Navigation | Ely/Lucide menu, back, forward, reload/stop with real disabled state |
| Address | domain + security display at rest, native Ely input when focused, Ctrl+L select-all |
| Suggestions | centered Ctrl+L palette, tab/bookmark/history matches for queries of 2+ characters, ArrowUp/ArrowDown selection, Enter opens selection; open tabs are included |
| Workspace | flattened space row, pinned/essentials section, bottom workspace switcher and add-workspace button |
| Tabs | favicon/title, active/hover states, close-on-hover, drag reorder, workspace drop targets, shift multi-select |
| Split view | 2-4 live Servo panes, per-pane active address/header, layout menu, close button, drag dividers with hover/active state |
| Glance | dimmed backdrop that closes on outside click, left-aligned close/expand/split actions, rounded live page panel, modifier trigger configurable in Settings, automatic cross-origin Glance for pinned/essential links |
| Menus/dialogs | native GPUI panels, positioned Servo context menus, form/select/dialog embedder controls |
| Settings | native Ely selects and buttons with real persisted values, appearance/browsing/privacy sections, per-site permission list with Forget actions, honest sandbox/download limitations |
| Empty/error | icon tile, concise heading/detail, keyboard hint; no mock marketing content |

## Design review loops

### Loop 1 findings and fixes

1. Server-decorated frame and disconnected window controls made the app feel like a test harness; replaced with GPUI client decorations and integrated controls.
2. A browser-wide utility toolbar contradicted Zen's single-toolbar vertical-sidebar model; navigation moved into the sidebar.
3. Web content touched the window edge with square clipping; added the inset, rounded content pane.
4. Text/emoji-style controls were replaced with native Ely Lucide icons and tooltips.
5. Generic tab icons were replaced with real Servo-fetched favicons plus safe fallback rendering.
6. The bottom utility row was cluttered; real actions moved into a compact browser menu.
7. Ctrl+L was only a sidebar field; added a centered history/bookmark suggestion palette.
8. Suggestion keyboard selection was invisible/non-functional; added capture-phase arrow handling and a clear selected row.
9. Split panes had no per-pane controls and nearly invisible dividers; added pane headers, layout menu, close action, and visible drag handles.
10. Glance was hard-coded and could clip; made it responsive with a dimmed backdrop and close/expand/split actions.
11. Settings was sparse and non-native; rebuilt it with Ely selects, grouped sections, and real privacy controls.
12. Context menus were centered instead of positional; they now use Servo's menu position.
13. Empty/error states were bare text; replaced with polished icon/heading/detail/hint states.
14. Window resizing relied on the server frame; added custom edge/corner resize hitboxes.

### Loop 2 findings and fixes

1. The full URL made the compact sidebar noisy; at rest it now shows the security icon and domain, while focusing reveals the editable URL.
2. The workspace row was an unnecessary boxed card; flattened it and added a small `SPACE` section label.
3. `New Tab` visually belonged to the pinned section; moved it ahead of pinned/tab sections.
4. Window controls were too large for a 244 px sidebar; reduced them to 30 px hitboxes while keeping navigation at 32 px.
5. Content-pane radius was too small compared with the reference; increased it within the required 6-10 px scale.
6. Compact mode's hover edge was effectively invisible; strengthened the affordance.
7. The sidebar resize handle worked but had no visual affordance or active state; added line, hover, and pressed feedback.
8. Split layout changes were not restored at startup because only the active tab was re-created; split-group tabs are now restored.
9. Ctrl+L suggestions could remain visible after navigation; the palette is driven by explicit query state and hides after submit.
10. Binary settings selectors contained duplicate entries; removed duplicates.
11. Changing the search engine stored a label instead of the URL template; fixed the persisted values.
12. Explicit dark chrome altered page legibility through the web color-scheme path; explicit chrome themes no longer force web content, while `System` remains host-driven.
13. The compact edge and pane dividers now have stronger hover/active affordances.
14. The default workspace color/icon were normalized to the neutral design system.
15. Workspace switching always chose the last tab; each space now remembers its active tab for the running session.
16. Glance split previously paired the preview with an unrelated workspace tab; it now keeps the source page beside the preview page.
17. Technical success messages such as `Web control opened` made the chrome feel like a harness; they were removed, while errors remain visible.
18. Focus could disappear after the command palette closed, leaving shortcuts/Escape inert; the root now uses an Ely `FocusScope` that reclaims focus when an input leaves the tree.
19. Browser overlays did not dismiss Servo context/select controls; opening browser chrome or pressing Escape now drops those controls through Servo's dismissal path.
20. A press landing exactly during GPUI's tooltip delay could leave the tooltip permanently above the browser menu; the vendored GPUI patch cancels pending tooltips on press.
21. Downloads looked like an available feature although Servo cannot implement it honestly; the menu row is now visibly disabled as unsupported.
22. Horizontal/vertical splitting silently discarded a third or fourth shift-selected tab; explicit multi-selection now supports up to four panes in every layout while the unselected fallback remains two (or four for grid), and selected rows receive a visible accent state.
23. The full-size web pane carried a blurred drop shadow over nearly the whole window; regression measurement exposed a large software-rendering cost on llvmpipe, so the pane now uses radius, border and layered contrast without that hot-path shadow.

## Evidence

The final PNG evidence lives in `docs/evidence/` with the test matrix in `TESTING.md`. Screenshots are direct window captures at the sizes named in their filenames; they are not mockups or desktop compositions.
