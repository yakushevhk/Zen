# Test evidence

## Automated checks run locally

At the tested checkpoint these completed successfully:

```text
cargo fmt --all --check                         pass
cargo clippy --workspace --all-targets -- -D warnings  pass
cargo test --workspace                           pass
```


## Web dialog ownership regression coverage (dialog/unload milestone)

| Case | Evidence |
| ---- | -------- |
| Alert/confirm/prompt native rendering and response | GUI clickthrough `ready-p0dlg-d1/d3-crop/d4-crop.png` — prompt seeds the page default once per presented control |
| beforeunload surfaces native Stay/Leave | GUI `ready-p0dlg-d7-v.png`; deterministic engine regression `servo_beforeunload_stay_and_leave_gate_navigation` (deny keeps original document, allow navigates) |
| Escape means stay | GUI `ready-p0dlg-d12-crop.png` — original document intact after Escape |
| Stay keeps original document | GUI `ready-p0dlg-d13-crop.png` |
| Leave navigates | GUI `ready-p0dlg-d11-v.png` — second fixture loaded |
| Permission prompt with honest origin disclosure | GUI `ready-p0dlg-d17-v.png` |
| File chooser native dialog + portal-blocked completion | GUI `ready-p0dlg-d14-crop.png`; OS picker completion BLOCKED on this VM (no xdg-desktop-portal) — stale-submit fencing (tab+generation+active+in-flight token) enforced in code |
| 100 dialog open/respond cycles | process/fd counts before/after (see milestone report) |
| Background prompt no longer overwrites foreground input | code: seeding moved out of the drain loop into `update_presented_control`, keyed by control id |
| Cached permission auto-allow staleness | code: same tab+origin fencing as manual `respond_permission` before any automatic decision |

## Staged atomic import regression coverage (staged-import milestone)

| Case | Evidence |
| ---- | -------- |
| Source replaced then deleted after preview | `staged_import_survives_source_replacement_and_deletion` — confirmation applies exactly the staged copy, original URL only |
| HTML over-limit (>10000 entries) | `html_overlimit_import_fails_before_any_mutation` — error before any insert; pre-existing bookmarks untouched |
| Duplicate variants (host case, fragment, trailing slash) | `canonical_dedup_reports_exact_counts_across_json_and_html` — canonical in-payload and against-state dedup, exact added counts across JSON+HTML |
| Malformed/unsupported/empty inputs | `malformed_and_unsupported_imports_never_mutate_state` — zero mutation for garbage bytes, linkless HTML, wrong format tag |
| sha256 digest correctness | `sha256_hex_matches_known_vector` — FIPS test vectors |
| Serialization/restart roundtrip | `staged_import_roundtrips_through_restart` |
| 100 stage/apply/discard cycles | `staged_apply_discard_100_cycles_leak_no_handles` — zero surviving fds referencing the source |
| Modal keyboard/Escape/focus, portal completion | BLOCKED on this VM: xdg-desktop-portal and its bus are absent, so the file picker cannot complete — GUI-verified honest visible failure (`Import file dialog failed: ZBus Error ... /run/user/1000/bus`, `ready-p0e2-import-portal-failure.png`), no fallback path. The status strip was previously hidden while the settings panel was open; that suppression is removed so the failure is actually visible from the panel where the import button lives. Modal cancel/Escape paths are wired through `close_overlays` and the Cancel button in code; the modal itself is unreachable without a portal. |

GL integration tests are `#[ignore]` because they need a real display/GL stack. They must be invoked individually because Servo global options can be initialized once per process:

```text
servo_engine_loads_js_css_input_resize_and_multiple_tabs   pass (0.62 s final redesign run)
servo_private_storage_is_isolated_from_persistent_profile  pass (4.51 s ready/P0-C run; also asserted zero private storage files)
servo_public_wpt_dom_subset                                pass (3/3 files, 5.38 s final redesign run)
```

The WPT smoke subset uses public WPT `testharness.js` and DOM node tests vendored unchanged except runtime result instrumentation injected by the local server. It is a smoke subset, not a conformance claim.

## Controlled fixture

`fixtures/browser-test.html` exercises JavaScript, cookies, localStorage, links, forms, color/file/select controls, dialogs, geolocation, notifications, fullscreen, scrolling and a small generated video. It is served only from loopback during tests.

## Manual real-GUI evidence matrix

| Feature | Gesture/input | Actual observed result | Evidence status |
|---|---|---|---|
| page load | open local fixture URL | title/page rendered; JS status changed | verified interactively |
| JS execution | load fixture | DOM updated by script | verified interactively + integration test |
| form typing | click input, type, submit | typed text appeared in output DOM | verified interactively |
| link navigation | click fixture link | second page loaded | verified interactively |
| cookies | controlled fixture/runtime | cookie present in memory; private cookie does not persist after private restart | integration test; persistent restart limitation found |
| select control | click `<select>`, choose second option | dropdown stayed open after vendored focus fix and selection applied | verified interactively |
| alert/confirm/prompt | click corresponding buttons | native GPUI overlays appeared; prompt editing accepted input | verified interactively |
| color picker | click color input | native control overlay appeared | verified interactively |
| context menu | right-click link, choose open in new view | second real engine tab loaded target | verified interactively |
| permissions | click geolocation/notification buttons | permission prompt appeared; decision persisted in status/settings | verified interactively |
| split view | create horizontal/grid split | two live pages verified earlier; four live pages verified in grid | verified interactively; slow under llvmpipe |
| split resize | drag divider | pane sizes changed and ratios `[0.267, 0.733]` persisted; grid column widths also visibly changed | verified interactively |
| glance | Alt-click link | overlay displayed live second fixture | verified interactively |
| address bar | Ctrl+L, type replacement URL | existing text was selected/replaced; public HTTPS page loaded without stale autocomplete | verified interactively |
| command palette | Ctrl+Shift+P, Escape | palette opened/closed and focus returned to web content | verified interactively |
| theme | Ctrl+Shift+D | chrome/content chrome colors switched dark | verified interactively |
| new tab/split shortcut | Ctrl+T then Alt+Ctrl+H | second tab created and horizontal split appeared in scripted recording | verified in `gui-demo.mp4` |
| multi-window | Ctrl+N | independent second root browser process/window appeared | verified interactively |
| private window | launch `--private` | separate private window used unique owner-only ephemeral root; root removed after clean exit; killed private process left zero files in profile root | verified interactively |
| TLS failure | open self-signed loopback HTTPS | certificate error shown; no silent bypass | verified interactively |
| packaged artifact | extract tar.xz, verify sha256, launch fixture | extracted binary opened rendered controlled page | verified in `install-smoke.png` |
| crash restore | `kill -9`, relaunch | prior tabs/split layout restored | verified interactively |
| media | click video control | controlled unprotected video playback position advanced in the P0-I exclusion run; full media parity/control correctness remains incomplete | partially verified; documented limitation |
| notification display | grant permission/click fixture | prompt verified, actual notification not visually confirmed | unproven |
| file picker | click file input | control path exists, end-to-end selection/upload not proven | unproven |

## Native visual-redesign verification

These checks were run against real windows on the VM display. Key page, address, split and Glance captures were refreshed after the final visual performance adjustment; the remaining overlay/size captures differ only by the removal of the almost invisible full-pane drop shadow. The focus-scope correction has no visual effect and was itself exercised in the final debug binary. The final `redesign-gui-demo.mp4` was re-recorded with the final release binary after that correction and the shadow optimization.

| Redesigned feature/state | Gesture/input | Actual observed result | Evidence |
|---|---|---|---|
| before/after comparison | same Rust page/window size | old harness-like chrome replaced by compact graphite native chrome; upstream reference captured at the same size/page for review | `redesign-before.png`, `redesign-dark-normal.png`, `redesign-upstream-reference.png` |
| dark normal page | open public Rust page | large inset rounded web viewport, compact vertical sidebar, real site colors preserved | `redesign-dark-normal.png` |
| light mode | theme toggle/settings | separate light chrome without forcing inverse colors into web content | `redesign-light.png` |
| workspace/pinned tabs | seeded workspaces and pinned MDN | pinned/essentials separated from normal tabs; bottom workspace switcher visible | `redesign-workspace-pins.png` |
| Ctrl+L suggestions | Ctrl+L, type `rust` | mounted Ely input selects existing text; centered deduplicated history/bookmark suggestions accept keyboard selection | `redesign-address-palette.png` |
| split view | Alt+Ctrl+H / divider drag | live public pages in two panes, per-pane controls, divider active state | `redesign-split.png`, video |
| three-pane split | Shift-click two additional tabs, Alt+Ctrl+H | Rust, Example and GPUI render live in three horizontal panes; explicit shift selection is visibly highlighted before activation | `redesign-split-selection.png`, `redesign-split-three-panes.png` |
| four-pane grid | split grid layout | four live panes render simultaneously | `redesign-grid-four-panes.png` |
| Glance | Alt-click link | dimmed backdrop, rounded live preview, close/expand/split controls | `redesign-glance.png` |
| Glance split | Glance split control | source fixture and preview target open side by side rather than pairing an unrelated tab | `redesign-glance-split.png` |
| compact hidden/reveal | Ctrl+Shift+C, edge hover | sidebar hides completely and reappears as overlay on edge hover | `redesign-compact-hidden.png`, `redesign-compact-overlay.png`, video |
| settings | command palette → settings | native Ely selects/buttons and honest privacy limitations; Escape closes it and shortcuts still work | `redesign-settings.png`, video |
| unsupported downloads | open browser menu | Downloads row is visibly disabled/unsupported rather than fake-filled; tooltip does not stick over the menu after the GPUI race fix | `redesign-browser-menu.png` |
| network error | navigate to a refused loopback port | browser shell remains stable, but Servo's own plain error document is still shown; custom error-page parity is not claimed | `redesign-error-page.png` |
| context menu | right-click controlled fixture | positional menu at pointer; Escape/browser chrome dismisses it | `redesign-context-menu.png` |
| sidebar resize | stepped drag on right edge | width changed visually within 208-320 px bounds | `redesign-sidebar-resize.png` |
| small window | resize to 800×600 | chrome remains inside frame; no horizontal browser-chrome overflow observed | `redesign-small-800x600.png`, video |
| 1280×800 / 1920×1080 | resize window | layout adapts and content viewport remains clipped/inset | `redesign-1280x800.png`, `redesign-1920x1080.png` |
| workspace memory | switch Default ↔ Reference | each workspace returns to its runtime active tab | verified interactively and in video |
| end-to-end GUI script | type, submit form, open select/context controls, theme, split, compact, settings, workspaces, resize | 38 s silent recording, video-only stream, 660 KiB | `redesign-gui-demo.mp4` |
| final install smoke | extract final tar.xz, verify SHA-256, launch controlled fixture | extracted release binary opened and rendered the fixture | `redesign-install-smoke.png` |
| P0-E destructive clear | open Clear all data, cancel, confirm with bookmarks unselected | cancel left history unchanged; confirmed state had history 0, bookmark 1, permissions 0 in synthetic profile JSON | `ready-p0e-clear-confirmation.png`, `ready-p0e-after-clear.png` |
| P0-E native export dialog | click Export data in VM without xdg-desktop-portal session bus | no file written; visible truthful portal failure rather than arbitrary-path fallback | `ready-p0e-export-portal-error.png` |
| P0-I hibernation | open 12 controlled tabs with low test cap | clean inactive tabs close engine processes and show sleeping state; selecting one reloads it with explicit status | `ready-p0i-hibernate-12tabs.png`, `ready-p0i-hibernation-gui.txt` |
| P0-I unsaved-form heuristic | edit controlled input (or dispatch input events) then apply hibernation | mutated tab remains live/background while clean tabs suspend; detection is a best-effort in-page heuristic (document-start input/change event tracking plus DOM snapshot), not engine-verified dirty state — see ARCHITECTURE.md limits | `ready-p0i-dirty-input.png` |
| P0-I media exclusion | play controlled video then apply hibernation | media tab remains live/background because playback position would otherwise be lost | `ready-p0i-media-playing.png` |
| P0-I scroll restore | scroll controlled fixture, suspend, select tab | page reloads and captured scroll position is reapplied; JS/back-forward state is not claimed | `ready-p0i-scroll-before-sleep.png`, `ready-p0i-scroll-after-restore.png` |
| P0-I visible split panes | restore real 2/4-pane split sessions with extra hidden tabs | every visible pane stays live; only non-visible extra tab suspends | `ready-p0i-split-two-visible.png`, `ready-p0i-split-four-visible.png` |
| P0-I pinned exclusion | pin tab, select another, force hibernation with test cap zero | pinned background tab stays live while unpinned background tabs suspend | `ready-p0i-pinned-exclusion.png` |
| P0-I BGRA visual correctness | open controlled fixture after direct-BGRA readback | links/color input/video test colors remain correct rather than red/blue swapped | `ready-p0i-bgra-visual.png` |
| P0-I lazy restart | relaunch normal browser from saved 20-tab mixed session, then click one sleeping row | restart created only active webview (1 content process, 448.5 MiB RSS); click created exactly one additional webview/process and previous active became background | `ready-p0i-lazy-restart-before.png`, `ready-p0i-lazy-restore-click.png`, `ready-p0i-lazy-restart.txt` |
| P0-I hibernation opt-in default | launch 12 controlled tabs with default settings | zero tabs suspend; all 12 content processes stay alive for the full observation window, so canvas/JS/application state is preserved by construction | `ready-p0i-optin-regression.json` |
| P0-I hibernation opt-in enabled | same with `ZEN_HIBERNATE_INACTIVE=1` test override | policy reproduces: processes settle at 9, suspended lifecycle entries appear; exclusions unchanged | `ready-p0i-optin-regression.json` |
| P0-I hibernation setting UI | open native settings | clear "Sleep inactive tabs" control defaulting to Off with concise reload/data-loss disclosure | `ready-p0i-hibernation-setting.png` |
| P0-I stale-check invalidation | unit: toggle-off mid-check, visibility epoch change, navigation, closed tab | in-flight checks can never close a tab once stale (`suspension_check_staleness_covers_toggle_activation_and_navigation`); migration tests prove old settings stay off | unit tests |

HiDPI behavior is **not claimed**: the VM verification display was effectively 1× scale. Wayland/macOS/Windows visual behavior is also untested.

## Known negative test results

- Sandboxed Linux content process testing is unstable here: `ZEN_ENABLE_SANDBOX=1` reproduced a MemoryProfiler `UnregisterReporter` thread panic and Servo logged missing sandboxed-process `wait()` support; sandbox remains opt-in experimental.
- Persistent cookies/localStorage now pass the controlled three-restart/two-profile/two-origin/clear regression (`tests::servo_persistent_storage_survives_restarts_and_clears`); broader storage types and crash-time flush guarantees remain unclaimed. The private test demonstrates memory-only ephemerality.
- HTML `download` behavior cannot be tested honestly because Servo 0.9 does not implement the required attribution/manager API.
- A self-signed TLS endpoint fails rather than being silently accepted. The vendored Servo certificate page now shows an explicit warning and no override button; browser chrome does not claim validated TLS because Servo 0.9 exposes no connection/certificate state API.

## Evidence artifacts

Captured evidence in this repository:

- `docs/evidence/gui-light-fixture.png` and `docs/evidence/gui-dark-fixture.png` — controlled fixture in light/dark chrome.
- `docs/evidence/gui-prompt.png` — native prompt embedder control.
- `docs/evidence/public-https-example.png` — real public HTTPS navigation after Ctrl+L select-all replacement.
- `docs/evidence/multiwindow-processes.png` — second independent browser process/window.
- `docs/evidence/grid-four-live-pages.png` — four live pages in grid split.
- `docs/evidence/grid-resize-drag.png` — grid after a real divider drag changed column widths.
- `docs/evidence/private-window.png` — private window with ephemeral profile.
- `docs/evidence/certificate-error.png` — self-signed TLS fails closed.
- `docs/evidence/benchmark-50-tabs.png` — 50 live controlled tabs during memory measurement.
- `docs/evidence/install-smoke.png` — extracted packaged binary loading the controlled fixture.
- `docs/evidence/gui-demo.mp4` — earlier scripted recording of real GUI typing, navigation, palette, dark theme, tab creation, split view and divider interaction.
- `docs/evidence/redesign-before.png` and the `redesign-*.png` series — direct window captures of the redesigned browser in the states named above.
- `docs/evidence/redesign-gui-demo.mp4` — final 38 s silent video-only GUI recording of controlled/public navigation, form typing/submission, select/context controls, theme, split, compact mode, settings, workspace switching and resizing.
- `docs/evidence/ready-p0i-*.png` and `ready-p0i-hibernation-gui.txt` — direct Xvfb window captures and exact lifecycle/process-count notes for hibernation, unsaved-form-heuristic/media/pinned exclusions, lazy reload, scroll restoration and 2/4-pane split visibility.
- `docs/evidence/ready-p0i-engine-render-pipeline.json` — release-mode per-stage paint/readback/present timings at 1/2/4 equal-total-pixel panes.
- `docs/evidence/ready-p0i-hibernation-benchmark.json` — raw 1/5/20/50/100-tab hibernation and 50-tab live-control RSS/PSS/CPU/process/FD/thread measurements.
- `docs/evidence/ready-p0i-same-viewport-scroll.json` — raw same-800×600-viewport scroll CPU comparison against the checksum-verified v0.2 control binary.
- `docs/evidence/ready-p0i-same-viewport-scroll-size5-recheck.json` and `ready-p0i-bgra-ab-scroll-probe.json` — supplementary clean 5-tab recheck and direct-BGRA/forced-RGBA comparison probes.

| Fail-closed remote gate: typed remote navigation shows native blocked page, zero network | GUI clickthrough | `docs/evidence/ready-p0fc-remote-blocked-native.png` | PASS |
| Fail-closed remote gate: in-page link click to remote blocked, fixture page intact | GUI clickthrough | `docs/evidence/ready-p0fc-link-click-blocked.png` | PASS |
| Unsafe opt-in disclosure text differs and is persistent | GUI clickthrough | `docs/evidence/ready-p0fc-unsafe-optin-warning.png` | PASS |
| Contradictory sandbox flags refuse engine startup (fail-closed) | GUI/log | launcher log `refusing engine startup` | PASS |
| Palette: keyboard Up/Down/Enter/Escape hints, selected row, fresh query on reopen | GUI clickthrough | `docs/evidence/ready-p1ux-palette-keyboard.png`, `ready-p1ux-palette-fresh-query.png` | PASS |
| Palette: responsive centered width at 800x600, no clipping | GUI clickthrough | `docs/evidence/ready-p1ux-palette-narrow-800.png` | PASS |
| Fail-closed remote gate: loopback fixture loads fully by default, warning strip visible | GUI clickthrough | `docs/evidence/ready-p0fc-loopback-loads-warning-strip.png` | PASS |
| Sandbox capability probe: seccomp filter installs but rendering never completes; upstream profile lacks font paths | Empirical probe | `docs/SECURITY.md` sandbox row, `/proc/<pid>/status` evidence | PASS |
| Navigation policy loopback/scheme matrix | Unit | `zen-engine` `loopback_gate_matches_only_loopback_and_local_schemes` | PASS |
| Glance: alt+click opens ephemeral engine-backed overlay on loopback fixture; process count +1 | GUI clickthrough | `docs/evidence/ready-p1gf-glance-open.png` | PASS |
| Glance: Escape close returns engine process/fd counts to baseline, no orphan | GUI + /proc counts | 3 procs/205 fds before and after | PASS |
| Glance: 100 open/close cycles — zero process/fd delta | Scripted xdotool cycle | baseline (3,205) final (3,205) delta 0/0 | PASS |
| Glance: meta-refresh redirect followed inside overlay; promote opens final page in a new tab, opener intact | GUI clickthrough | `docs/evidence/ready-p1gf-glance-redirect.png`, `ready-p1gf-glance-promoted.png` | PASS |
| Glance: split-from-glance preserves source tab state, correct final URL, status branch | GUI clickthrough | `docs/evidence/ready-p1gf-glance-split.png` | PASS |
| Glance: overlay clamps inside 800x600 and 700x420 viewports | GUI clickthrough | `docs/evidence/ready-p1gf-glance-narrow800.png`, `ready-p1gf-glance-short700.png` | PASS |
| Glance: opener tab close tears down glance, no orphans (5 to 3 procs) | GUI clickthrough | proc count evidence | PASS |
| Glance: light theme overlay | GUI clickthrough | `docs/evidence/ready-p1gf-glance-light.png` | PASS |
| Glance overlay size/fencing pure logic | Unit | `zen-ui` `glance_overlay_size_stays_inside_narrow_and_short_viewports` | PASS |
| Find: bar renders clear of warning strip, accurate count (4 for fixture) | GUI clickthrough | `docs/evidence/ready-p1gf-find-count4.png` | PASS |
| Find: stepping scrolls page to off-screen match with painted selection highlight (Servo has no window.find; real Range/Selection stepping) | GUI clickthrough | `docs/evidence/ready-p1gf-find-step-scroll.png` | PASS |
| Find: deterministic engine regression — exact counts (3/0/empty), selection text, forward/backward/wrap indices, tail-match scroll | Engine integration | `zen-tests` `servo_find_count_and_selection_stepping` (release, 1 passed) | PASS |
| Find: tab activation re-runs query — count 4 restored on returning to fixture tab; blank tab shows truthful Unavailable/0 rather than perpetual loading | GUI clickthrough | z53/z60-z61 sequence notes | PASS |
| Find: rapid query replacement A-B-A shows final query count only | GUI clickthrough | rapid zzzzz to fixture retype, count 4 | PASS |
| Find: Cyrillic input renders, truthful zero count | GUI clickthrough | `docs/evidence/ready-p1gf-find-ru.png` | PASS |
| Find: responsive width inside 800x600 window | GUI clickthrough | `docs/evidence/ready-p1gf-find-narrow800.png` | PASS |
| Find: generation/tab fencing pure logic | Unit | `zen-ui` `find_response_fencing_rejects_stale_generation_and_inactive_tab` | PASS |
| Find: bar width clamp pure logic | Unit | `zen-ui` `find_bar_width_clamps_to_viewport` | PASS |
| Mouse input: clicks land on intended elements with warning strip visible | GUI clickthrough | `docs/evidence/ready-p1gf-input-accurate.png` (Alert hit exactly) | PASS |
This file intentionally distinguishes observed behavior from desired behavior; absence of evidence is not treated as success.

| Theme propagation | `servo_theme_reaches_existing_and_new_tabs_and_zoom_applies` | engine regression: explicit dark reaches existing tab via prefers-color-scheme, new tab inherits it without further theme() call, 150% zoom shrinks CSS viewport |
| Fullscreen events | `servo_fullscreen_events_reach_embedder` | engine regression: requestFullscreen/exitFullscreen surface FullscreenChanged enter+exit events to the embedder |
