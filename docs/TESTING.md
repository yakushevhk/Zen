# Test evidence

## Automated checks run locally

At the tested checkpoint these completed successfully:

```text
cargo fmt --all --check                         pass
cargo clippy --workspace --all-targets -- -D warnings  pass
cargo test --workspace                           pass
```

GL integration tests are `#[ignore]` because they need a real display/GL stack. They must be invoked individually because Servo global options can be initialized once per process:

```text
servo_engine_loads_js_css_input_resize_and_multiple_tabs   pass (0.32 s final run)
servo_private_storage_is_isolated_from_persistent_profile  pass (3.50 s final run)
servo_public_wpt_dom_subset                                pass (3/3 files, 3.78 s final run)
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
| private window | launch `--private` | separate private window used ephemeral root; root removed after clean exit | verified interactively |
| TLS failure | open self-signed loopback HTTPS | certificate error shown; no silent bypass | verified interactively |
| packaged artifact | extract tar.xz, verify sha256, launch fixture | extracted binary opened rendered controlled page | verified in `install-smoke.png` |
| crash restore | `kill -9`, relaunch | prior tabs/split layout restored | verified interactively |
| media | click video control | pause icon changed but timestamp did not advance in observed run | failed/unproven; documented limitation |
| notification display | grant permission/click fixture | prompt verified, actual notification not visually confirmed | unproven |
| file picker | click file input | control path exists, end-to-end selection/upload not proven | unproven |

## Known negative test results

- Sandboxed Linux content process exits/fails in this environment; sandbox remains opt-in experimental.
- Cookies/localStorage did not reliably survive persistent Servo process restart. The passing private test demonstrates ephemerality, not persistent storage correctness.
- HTML `download` behavior cannot be tested honestly because Servo 0.9 does not implement the required attribution/manager API.
- A self-signed TLS endpoint fails rather than being silently accepted; the resulting error UI is engine-generated and unpolished.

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
- `docs/evidence/gui-demo.mp4` — scripted recording of real GUI typing, navigation, palette, dark theme, tab creation, split view and divider interaction.

This file intentionally distinguishes observed behavior from desired behavior; absence of evidence is not treated as success.
