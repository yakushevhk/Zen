# Owner full audit `OWNER-FULL-AUDIT-ZEN-1227-1751`

This is a bounded engineering audit of the existing Linux/X11 GPUI/Servo preview, not a production-readiness claim. Starting pushed HEAD was `f28f8c291bff1767a36383aab1af5d858ef0bc12` on `devin/1798323443-zen-parity-closure`; branch, remote and working tree were checked before editing. All runtime checks use loopback synthetic fixtures in `fixtures/`; no external browsing, account, protected content or upstream branded asset is used.

## P0/P1/P2 findings, before test and after test

| Priority | Finding and source location | Before evidence | Correction / exact reason left open | After evidence |
|---|---|---|---|---|
| P0 | Containers/contextual identities are cosmetic only. `crates/zen-engine/src/lib.rs:759-826` has no user-context/container parameter; vendored Servo hardcodes top-level `is_private=false` at `vendor/servo-constellation/constellation.rs:3506-3507`; storage/resource separation is only public/private at `vendor/servo-constellation/event_loop.rs:64-72`. | PARITY said FAIL but had no direct reproducing boundary test. | **Not fixed.** Servo 0.9 embedder API exposes only binary public/private resource/storage buckets, not arbitrary per-container cookie/localStorage/profile partitions. Implementing a fake UI label would be unsafe and dishonest. | Ignored repro `servo_container_field_does_not_isolate_storage_repro` at `crates/zen-tests/src/lib.rs:366-418` intentionally proves two same-origin normal-profile tabs share the public cookie/localStorage bucket. It is part of `scripts/test-engine.sh`; the row stays FAIL. |
| P0 | 50-tab memory regression: pre-fix exact visual-reset median peak RSS/PSS was `8208.6/3322.1` MiB vs baseline `8149.5/3297.5`. | Existing 3-run JSON documented the regression but not the mechanism. | The baseline had one small document-start script; the visual-reset candidate added a second, larger dark-canvas script. Servo evaluates each user script in every page realm (`vendor/servo-script/dom/userscripts.rs:10-30`). The correction removes that per-realm script entirely: the small dirty tracker remains alone and the canvas behavior is a user-origin stylesheet at `crates/zen-engine/src/lib.rs:49-55`, registered once at `crates/zen-engine/src/lib.rs:659-665`. Servo user stylesheets are user-origin and author rules have precedence, as covered by Servo's own user-content-manager test. Hidden-tab visibility notifications are cached so a render cannot resend the same state for every tab (`crates/zen-ui/src/lib.rs:4497-4508`), while hidden webviews are still resized to 1×1. Benchmark harness cleanup also kills the browser process group (`scripts/benchmark.py`). | Final repeated numbers below. The conclusion is deliberately not a winner claim. |
| P0 | Unstyled local error/404 documents were effectively unreadable in dark mode: the canvas remained white while default text was light, as visible in the first owner-audit capture. | `candidate-error-dark-1200x820.png` initially showed light gray error text on a white surface. | The dark-canvas fallback at `crates/zen-engine/src/lib.rs:49-55` is now declarative user-origin CSS inside `prefers-color-scheme: dark`. It applies to unstyled documents without running page-realm JavaScript, and normal author background rules win by cascade rather than by a fragile scanner. | Focused ignored integration test `servo_dark_canvas_fallback_preserves_explicit_author_background` passes; fresh exact-binary error capture below. |
| P0 | Keyboard-only Ctrl+L navigation corrupted live page state: the address input is inside the broad `web-content` key-handling parent, so typed omnibox characters bubbled and were also forwarded to the still-focused page input. | Exact-binary interactive repro: type `typed state123` in the controlled form, Ctrl+L → type dashboard URL → Enter → Alt+Left; the restored field began `typed state123http://12…` (`validation-back-page-state.png`). | `crates/zen-ui/src/lib.rs:6950-6967` now forwards non-modifier keyboard input to Servo only while the actual web-content focus handle is focused; chrome/input focus no longer double-types into pages. | PASS on exact rebuilt binary: restored controlled input remained exactly `typed state123`; typing `ok` after clicking the page produced `typed state123ok` (`validation-back-page-state-fixed.png`, `validation-web-input-normal-typing-fixed.png`). |
| P1 | Compact HideBoth hover reveal duplicated navigation controls: the temporary horizontal strip and the revealed sidebar both carried menu/back/forward/reload. | Exact-binary screenshot `validation-compact-hover-reveal.png`. | `crates/zen-ui/src/lib.rs:5546-5550` detects the revealed toolbar overlay and `crates/zen-ui/src/lib.rs:5852-5858` suppresses the duplicate sidebar navigation row only in that overlay state. | PASS on exact rebuilt binary: compact hover exposes the horizontal controls once and the revealed sidebar no longer duplicates that row (`validation-compact-hover-reveal-fixed.png`). |
| P1 | Integrated toolbar/omnibox did not use available width like upstream: pre-fix `crates/zen-ui/src/lib.rs` (f28 lines 5391-5423) calculated a clamped fixed width and centered it with flexible spacers. | Same-fixture upstream/candidate captures showed an unnecessarily narrow centered field. | The field is now flexible, left-aligned and bounded at 860px; toolbar tint uses raised surface rather than sunken canvas (`crates/zen-ui/src/lib.rs:5392-5443`). | Fresh exact-binary screenshots at 320/600/1200 dark+light, plus geometry/pixel measurements below. |
| P1 | Loopback HTTP pages were shown with the same insecure-network warning as remote HTTP: pre-fix `connection_security` had only `HttpInsecure` at f28 `crates/zen-ui/src/lib.rs:561-583`. | Focused test initially failed because `HttpLoopback` did not exist. | Loopback host literal/domain classification is explicit at current `crates/zen-ui/src/lib.rs:561-608`; remote HTTP remains insecure and HTTPS is still honestly “unknown”, not trusted. | Workspace unit test passes for `127.0.0.1`, `localhost` and `[::1]`; fresh omnibox capture shows the neutral local indicator. |
| P1 | GPUI window minimum was 760×500 at f28 `crates/zen-browser/src/main.rs:187`, making the required 320×240 edge capture impossible as a real declared window size. | Prior 320×240 evidence depended on resizing below the declared minimum in some paths. | Minimum is now the tested supported floor 320×240 at current `crates/zen-browser/src/main.rs:187`. | Fresh exact-binary capture proves a real 320×240 window with compact rail, visible close/menu control and painted warning. |
| P1 | Rail row density and light active-row contrast remained generic: f28 design tokens used row height 44px, dark surface `#202020`, sunken `#171717`, light sunken `#e3e3e3`, light active `#d5d5d5`. | Pixel comparison against the valid upstream captures: dark rail was 9 RGB units too light and light selected rows inverted the upstream hierarchy. | Tokens now use 40px rows and closer neutral surfaces at `crates/zen-ui/src/design.rs:10-15`; light hover/active use the same light-row hierarchy observed upstream. | Fresh exact-binary captures and measurements below; upstream-specific animations/mods remain PARTIAL. |
| P2 | Previous benchmark/interrupts could leave browser process-group children behind. A deleted-binary 50-tab parent initially looked like a leak, but it was not attributable to the exact final binary because `/proc/<pid>/exe` was deleted. | Operational evidence, not a product verdict. | Benchmark cleanup now targets the launched process group as well as the visible child tree. Stale pre-audit processes were killed before final repeated measurements. | Harness syntax check passes; exact repeated benchmark had zero failed runs. |
| P2 | Split/Glance and loading/error/navigation states needed re-review after the visual reset. | Prior evidence existed but used the pre-audit binary hash. | No additional split/Glance structural defect was found in source review: pane header height is zero and contextual controls are rendered only for the active split pane (`crates/zen-ui/src/lib.rs:6172-6252`, `6568-6711`). | Broad interactive regression on the immediately preceding binary covered split/unsplit, Glance, loading, error and navigation states; the final binary retest focused on the two chrome/input fixes and did not claim a fresh full-journey rerun. |

## Containers/contextual identity verdict

The repro does **not** prove isolation; it intentionally documents and detects the current absence of isolation. `storage-write.html` writes `isolation_server=1` and `localStorage.zen-persist=yes`; `storage-read.html` in a separate same-origin tab can read both. This matches the Servo constellation design: private mode is a single binary bucket, not an arbitrary user-context matrix. The embedder cannot safely assign separate containers to same-origin tabs through the public `WebViewBuilder`/`UserContentManager`/load-data API. Therefore no cosmetic container selector or per-tab isolation claim was added. At that gate the correct status remained **FAIL**; the later `OWNER-AUDIT-1228-0035-ZEN` separate persistent profile/window prototype is a real partial boundary, but per-tab containers still require Servo per-context storage/resource partitioning and are not claimed.

## Memory investigation

Method: same VM, same loopback `browser-test.html`, release candidate versus stored baseline binary `2462c92fdd1cb721921dd508471fe9b27a42aa69`, three repeated runs at 1/10/50 tabs. RSS/PSS sum the whole child tree; peak values are sampled every 50ms. CPU uses `/proc` jiffies and small differences below one tick per second are not meaningful. Failed runs are reported separately, not hidden.

| Tabs | Baseline peak RSS/PSS MiB | Candidate peak RSS/PSS MiB | Baseline idle/scroll CPU % | Candidate idle/scroll CPU % | Processes baseline/candidate |
|---:|---:|---:|---:|---:|---:|
| 1 | 472.0/387.0 | 468.4/383.8 | 0.33/49.52 | 0.33/57.75 | 2/2 |
| 10 | 1874.6/927.7 | 1880.3/927.5 | 0.33/50.79 | 0.98/56.15 | 11/11 |
| 50 | 8158.4/3323.7 | 8171.8/3327.6 | 0.64/45.38 | 0.63/54.56 | 51/51 |

All nine runs per row succeeded. Detailed median/p95/variance tables and raw arrays are in `docs/BENCHMARKS.md` plus `docs/evidence/visual-reset-1227/benchmark-baseline-3run.json` / `benchmark-candidate-3run.json`. The final 50-tab difference is `+13.4` MiB peak RSS and `+3.9` MiB peak PSS. This is not a retained-surface/process-count regression; CPU is not claimed as improved and scroll CPU was worse/noisier in the candidate.

Process-lifecycle result: the architectural probe earlier in this audit (before the final user-stylesheet refinement) showed baseline and candidate trees both reporting 51 processes at 50 live controlled tabs; the exact final repeated benchmark independently confirms 51/51 processes and 3252/3250 FDs. At the 30-second matched sample, baseline was `8135.4/3301.4` MiB RSS/PSS and candidate `8132.3/3288.0` MiB; main threads were 1259 in both, and child medians were within 0.31MiB RSS / 0.04MiB PSS. Thread-name shape is also the same (`zen`, `llvmpipe-*`, `zen:disk$0`, `WRWorker*` counts). This does not support retained extra surfaces or extra process lifecycle in the candidate.

Hidden tabs are still live content processes in the default benchmark mode. The UI hides/throttles invisible webviews and resizes them to 1×1 and caches visibility notifications at `crates/zen-ui/src/lib.rs:4497-4508`, but it does not discard them silently; opt-in hibernation remains separate because it reloads pages and cannot honestly preserve unsaved state. Before the `OWNER-AUDIT-1227-2220-ZEN` correction, external SIGTERM could leave content children running in both baseline and candidate, so historical benchmark scripts cleaned the controlled process group. That was a shared lifecycle limitation, not a candidate memory regression; the new 2220 section records the corrected exact-binary signal matrix.

## Visual and user-journey re-review

Exact final captures were retaken from release sha256 `ba490950f4abe010cfdcee9df981732c65b4964a704ab5b9ee76146a01f71a6e` on Xvfb at real 320×240, 600×480 and 1200×820 sizes in dark and light where applicable. `scripts/check-visual-evidence.py` passed all exact-size, rail-color, active-row, Glance, error-canvas and warning checks.

| Measurement | Upstream/reference | Final candidate | Verdict |
|---|---:|---:|---|
| Expanded rail boundary at 1200×820 | x=186 | x=186 | matched exactly |
| Dark dominant rail RGB | (19,19,19) | (20,20,20) | within 1 |
| Dark active row RGB | (50,50,50) | (52,52,52) | within 2 |
| Light dominant rail RGB | (233,233,233) | (233,233,233) | exact |
| Light active row RGB | (250,250,250) | (250,250,250) | exact |
| Unstyled dark 404 canvas at content pixel | previously white/unreadable | RGB (28,27,34), light text readable | fixed |
| Glance backing/center pixels | broad centered dimmed overlay | backing (139,139,139), center painted (244,245,247) | pass |
| 320×240 warning | must remain legible | two-line painted warning, compact rail/menu/close visible | pass |

Before/after evidence is in the same directory: `before-owner-1751-*.png` preserves the starting f28 captures; final `candidate-*.png` files are after. Matched full-size upstream references and composed dark/light same-fixture comparisons are retained as independent PNGs. This is close upstream-informed geometry, not pixel-perfect upstream parity: native font rasterization, animations, upstream mods/gradient system, favicon behavior and some density/polish remain PARTIAL.

User journeys were first exercised broadly on the immediately preceding exact binary: open loopback dashboard, typed navigation, Back/Forward, loading/error surfaces, compact/expanded rail, light/dark theme, library/history/downloads panels, settings open/search/close, split create/resize/unsplit, empty split, Glance open/close, command palette, browser menu, keyboard shortcuts, narrow 320×240 and medium 600×480 resizing. That broad pass exposed the keyboard focus-routing FAIL and compact duplication recorded above. After the two small chrome/input fixes, the final exact binary received a focused interactive retest proving the corrupted-form regression fixed, normal web typing still functional, and compact hover deduplicated; it did not rerun every unrelated journey. Anything not proven is marked as a gap rather than inferred.

The first automated upstream capture attempt in this audit opened upstream “Little Zen”; those images were rejected and not used as references. Valid existing full-window upstream captures were retained instead. The invalid prior `upstream-settings-appearance-light.png` remains explicitly excluded.

## Truthful limitations retained

Containers stay FAIL. OS sandboxing, DRM, WebExtensions, DevTools, binary download attribution, true browser audio-session mute, complete accessibility tree, real-site compatibility, synced multi-window state and non-Linux platforms remain BLOCKED/UNSUPPORTED/PARTIAL exactly as documented. The mandatory unsandboxed warning remains visible and expandable; it was not hidden for visual parity. Loading-spinner timing was not meaningfully tested because loopback fixture loads complete too quickly; library empty-state and download cancellation details were not freshly re-exercised after the final two-line chrome fixes, so those remain covered only by earlier evidence rather than inflated into new PASS claims.

## Owner gate `OWNER-AUDIT-1227-2030-ZEN`

This bounded follow-up started from pushed HEAD `a1a2b3942a3be5655e946dd32c4f95496d89e51d`. It used only controlled loopback fixtures, including the new threaded fixture server `scripts/fixture_server.py` (`/delayed.html`, `/delayed-error.html` and bounded `/large-download.txt`). No real sites, accounts, upstream assets or remote browsing were used.

| Priority | Finding and source location | Before evidence | Correction / exact reason left open | After evidence |
|---|---|---|---|---|
| P0 | Stop cancellation was cosmetic for a pending top-level navigation. Servo 0.9 exposed no embedder stop message; `window.stop()` did not abort the already-started constellation navigation. | `audit2030-before-cancel-*`: Ctrl+. or the stop control ended the visible spinner, but the delayed response still replaced the dashboard after its deadline. | Narrow vendored stop path added: `EmbedderToConstellationMessage::StopLoad` at `vendor/servo-constellation-traits/lib.rs:74`, `WebView::stop_load()` at `vendor/servo/webview.rs:568-572`, constellation pending-change removal/close at `vendor/servo-constellation/constellation.rs:5159-5176`, and engine use at `crates/zen-engine/src/lib.rs:901-906`. This is deliberately limited to pending top-level session-history changes and does not alter public/private storage boundaries. | Ignored integration repro `servo_stop_cancels_pending_delayed_navigation_repro` (`crates/zen-tests/src/lib.rs:441`) passes and is now in `scripts/test-engine.sh`; exact-binary `audit2030-final-cancel-*` shows cancellation, rollback and reload remaining on the dashboard. |
| P0 | The UI optimistically rewrote `tab.url` before commit in `navigate_active`, so a cancelled typed navigation could leave chrome/model state pointing at a URL that never committed. | Discovered during the first exact-binary cancellation pass: content stayed on the dashboard but the focused omnibox still showed the typed delayed URL. | Pending rollback state at `crates/zen-ui/src/lib.rs:913`, set only for issued typed navigations at `crates/zen-ui/src/lib.rs:2639-2679`, cleared on real `UrlChanged` at `crates/zen-ui/src/lib.rs:1865` and restored only on `Stopped` at `crates/zen-ui/src/lib.rs:1979-1995`. Blocked/error navigations are not rolled back because an error page legitimately represents the attempted target. | `audit2030-final-cancel-immediate-rollback.png`, `audit2030-final-cancel-after-deadline.png` and `audit2030-final-cancel-reload-remains-dashboard.png` prove content, omnibox and later reload all stay on the active dashboard. |
| P1 | Download cancellation was effectively unreachable: the confirmation appeared only after the whole text body had already been extracted, and completion could arrive in roughly 0.18s on fast loopback. | `audit2030-before-download-*`: active state was not meaningfully observable before completion; keyboard cancel/escape attempts were inert. | Text extraction is now chunked (`crates/zen-ui/src/lib.rs:499-543`, `3257-3367`) with validation of monotonically advancing chunk boundaries, a 10 MiB cap, cleanup of the temporary page global, atomic `.part`→final rename and explicit cancel handling at `crates/zen-ui/src/lib.rs:3122-3149`. | `audit2030-final-download-*`: active preparation was visible at 51%, cancel produced `Cancelled · 0 bytes · not written`, the downloads directory stayed empty, and an uncancelled retry completed byte-exactly (6,291,456 bytes, sha256 `84afd9101752a800fa956d094476042c0600736856f3baf18f58ea82cd80c3fa`). Caveat: fast loopback completion was detected about 0.31s after activation, so cancellation is real but manually marginal. |
| P1 | Download confirmation keyboard/focus behavior was broken: Tab/Shift+Tab/Enter/Space/Escape were inert and there was no visible focus ring. | `audit2030-before-download-keyboard-comparison.png` and related captures. | Replaced the hand-made overlay with Ely `Dialog` at `crates/zen-ui/src/lib.rs:9065+`, using its focus scope, focus trap, role/name, Escape/scrim close and focus return behavior. This is one bounded GPUI keyboard/focus improvement only; it is not a claim of platform accessibility-tree support. | `audit2030-final-dialog-*`: initial Cancel focus, Tab/Shift+Tab cycling, Space Cancel, Enter Save, Escape close and PageDown scrolling the underlying document after focus return all passed. |
| P1 | Loading-spinner timing, delayed error and Back/Forward needed direct delayed-fixture proof because normal loopback pages complete too quickly. | Prior audit explicitly listed loading-spinner timing as untested. | Added bounded delayed loopback endpoints; no product delay was introduced. | `audit2030-final-loading-pending.png` captured spinner/stop control about 0.71s after Enter and `audit2030-final-loading-complete.png` about 2.30s after Enter for a 1.8s fixture. `audit2030-final-delayed-error.png`, `audit2030-final-error-back-dashboard.png` and `audit2030-final-error-forward-error.png` passed. |
| P1 | Final-binary library empty states, split/Glance/navigation needed a fresh rerun rather than relying on earlier binaries. | Prior evidence was on older exact binaries. | No new defect found in these journeys. | Fresh exact-binary captures `audit2030-final-library-*`, `audit2030-final-split-*`, `audit2030-final-glance-*` and `audit2030-final-navigation-*` all passed; recordings are `audit2030-final-interactions.mp4` and `audit2030-final-interactions-3x.mp4`. |

The exact final binary used for the complete interaction rerun is sha256 `277bd1e515a3eb6329924c07ef9e7c6bd1c9aed6af5d58120f29ccd0c185e033`. Containers/contextual identities remain **FAIL** for the unchanged genuine engine-boundary reason above: public/private are the only real Servo storage buckets and arbitrary per-container isolation was not faked or compromised. Accessibility remains **BLOCKED/PARTIAL** exactly as before; the verified result is keyboard focus behavior inside this GPUI dialog, not a screen-reader or platform accessibility-tree claim.

## Process lifetime, signal cleanup and workspace-isolation disclosure (`OWNER-AUDIT-1227-2220-ZEN`)

Starting pushed HEAD was `8a6316c4c1b120504e1c60aee941edd0a9a1d759`; branch, remote and clean tree were checked before editing. The exact pre-fix defect was reproduced before implementation: with 10 loopback tabs the parent died immediately on external SIGTERM while 9 renderer children remained alive after reparenting to PID 1 ([raw repro](evidence/lifecycle-1227/lifecycle-2220-before-repro.txt)). All final validation here used the exact release binary sha256 `95dd0e99ebf02e218a729a295abec84812bf31d8e34280527fce47f179d42b24` and controlled loopback fixtures only.

### Implementation boundary

- `crates/zen-browser/src/main.rs:155-222` installs Linux SIGTERM/SIGINT/SIGHUP handlers before the GPUI window. The application callback performs only an async-signal-safe one-byte pipe write; a bridge thread forwards it to a foreground task. `crates/zen-browser/src/main.rs:228-249` then requests normal `cx.quit()` shutdown and starts an eight-second forced-exit backstop. Normal GPUI shutdown still owns session saving and Servo destruction; the backstop exists only if engine shutdown hangs.
- `vendor/servo-constellation/sandboxing.rs:256-262` passes the spawning parent's PID only to internal content-process launches. `crates/zen-browser/src/main.rs:254-270` uses that exact PID in a 100 ms orphan watchdog. A reparented content process self-exits; the browser never enumerates system processes and never sends a broad process-group kill as product behavior.
- `scripts/test-package-smoke.sh:10-21` now terminates the exact packaged parent process during harness cleanup instead of signaling its whole process group.
- There is no container selector in the workspace UI. To remove any implication that cosmetic workspace identity is storage isolation, `crates/zen-ui/src/lib.rs:8926` now explicitly says workspace identity is organizational only and does not isolate cookies or storage; exact-binary capture: [workspace non-isolation disclosure](evidence/lifecycle-1227/lifecycle-2220-workspace-nonisolation.png). Containers/contextual identities remain FAIL in [PARITY.md](PARITY.md).

### Exact-binary controlled matrix

The reproducible harness is `scripts/test-process-lifecycle.py`. It starts a separate one-tab browser using the same executable as an unrelated sentinel. Every test browser gets its own process group, all owned content children are verified in that group, and an additional sentinel process is intentionally joined to the same group. A same-group sentinel surviving therefore rules out hidden process-group cleanup, while the separate browser sentinel rules out global executable-name cleanup. The matrix is the full Cartesian product of 1/10/50 live loopback tabs and SIGTERM/SIGINT/SIGHUP/SIGKILL. Complete machine data: [lifecycle-2220.json](evidence/lifecycle-1227/lifecycle-2220.json); summary: [lifecycle-2220-summary.txt](evidence/lifecycle-1227/lifecycle-2220-summary.txt); representative pre-signal exact-binary capture: [10 loopback tabs](evidence/lifecycle-1227/lifecycle-2220-term-10-before.png).

| Case | Parent result | Owned content before / alive at parent exit / remaining | Persisted-state check |
|---|---:|---:|---|
| SIGTERM 1 tab | 0 after 0.114s | 1 / 0 / 0 | 1 tab saved; clean marker removed |
| SIGINT 1 tab | 0 after 0.065s | 1 / 0 / 0 | 1 tab saved; clean marker removed |
| SIGHUP 1 tab | 0 after 0.064s | 1 / 0 / 0 | 1 tab saved; clean marker removed |
| SIGKILL 1 tab | -9 after 0.032s | 1 / 1 / 0 | seeded bookmark preserved; unclean marker expected |
| SIGTERM 10 tabs | 0 after 0.114s | 10 / 0 / 0 | 10 tabs saved; clean marker removed |
| SIGINT 10 tabs | 0 after 0.166s | 10 / 0 / 0 | 10 tabs saved; clean marker removed |
| SIGHUP 10 tabs | 0 after 0.114s | 10 / 0 / 0 | 10 tabs saved; clean marker removed |
| SIGKILL 10 tabs | -9 after 0.036s | 10 / 9 / 0 | seeded bookmark preserved; unclean marker expected |
| SIGTERM 50 tabs | 0 after 0.266s | 50 / 0 / 0 | 50 tabs saved; clean marker removed |
| SIGINT 50 tabs | 0 after 0.216s | 50 / 0 / 0 | 50 tabs saved; clean marker removed |
| SIGHUP 50 tabs | 0 after 0.215s | 50 / 0 / 0 | 50 tabs saved; clean marker removed |
| SIGKILL 50 tabs | -9 after 0.069s | 50 / 48 / 0 | seeded bookmark preserved; unclean marker expected |

Every row passed with `same_process_group_proven=true`, the same-group sentinel alive, and both the unrelated browser parent and its content process alive. No row hit the eight-second forced fallback (`forced_timeout_logged=false`). For graceful signals, all owned renderer processes were already gone when the parent exited, which is consistent with normal constellation shutdown rather than post-exit orphan cleanup. For SIGKILL, renderers alive at parent death were gone within the four-second verification bound through the orphan backstop.

SIGKILL remains an explicit boundary: it cannot be caught, the parent cannot flush current in-memory state, and renderer orphan exit cannot run orderly engine shutdown. The matrix verifies only that pre-existing persisted seed data remains present/uncorrupted and that renderer lifetime is bounded; it does not claim SIGKILL preserves newly modified unsaved state. Graceful signal rows are the rows that prove session persistence.

### Gate validation

- fmt/clippy with warnings denied: PASS.
- 99 ordinary workspace tests: PASS.
- 17 selected Servo integration tests: PASS.
- Python helper syntax compilation: PASS.
- visual evidence mechanical check: PASS.
- release build: PASS; binary sha256 `95dd0e99ebf02e218a729a295abec84812bf31d8e34280527fce47f179d42b24`.
- package creation/checksum: PASS; archive sha256 `88425176a03f4e01f6a6185a4bfed7f085c9a80d88d6ef116e91f9256182f6e6`.
- extracted packaged executable byte comparison and Xvfb launch: PASS ([package smoke capture](evidence/lifecycle-1227/lifecycle-2220-package-smoke-extracted-release.png)).

## Same-profile multi-window ownership and persistence (`OWNER-AUDIT-1227-2330-ZEN`)

Starting pushed HEAD was `338c75055845b3277b9d1a05e2ecd49251d643f6` on `devin/1798323443-zen-parity-closure`; local HEAD and the remote branch were both verified at that exact commit before editing. All runtime evidence used disposable profiles and loopback static fixtures only. No real profile, account, remote site, broad process kill or profile-wide lock escalation was used.

### Pre-fix reproduction and actual defect boundary

The pre-fix exact release binary was sha256 `95dd0e99ebf02e218a729a295abec84812bf31d8e34280527fce47f179d42b24`. The controlled harness seeded one canonical sentinel tab/bookmark/history URL, opened two real simultaneous X11 windows, then used mouse motion/clicks and keyboard events to navigate, bookmark and create distinctly named workspaces in each window. Raw machine data, fixture hits, process logs and captures are preserved in [before evidence](evidence/multiwindow-1227/before/multiwindow-report.json).

The evidence did **not** prove direct stale same-file clobbering: the old ownership path had already placed secondary windows under hidden independent `default/instances/window-N/session.json` roots. It instead reproduced a different concrete defect in both close orders:

| Before case | Canonical primary state | Hidden secondary state | Persisted duplicates | Verdict |
|---|---|---|---:|---|
| regular+regular, close A→B | seed + A bookmark/history/workspace only | B bookmark/history/workspace only in hidden instance | 0 | hidden divergent state |
| regular+regular, close B→A | seed + A bookmark/history/workspace only | B bookmark/history/workspace only in hidden instance | 0 | hidden divergent state |
| regular+private | regular sentinel persisted; private URL absent | private ephemeral profile removed | 0 | no private leak reproduced |
| primary SIGKILL, secondary active, restart | primary autosaved bookmark/history survived | secondary hidden state did not overwrite canonical state | 0 | no clobber reproduced |

The visual difference was direct: the primary restored the seeded dashboard, while the same-profile secondary opened a blank New Tab with no bookmarks/recent entries ([before primary](evidence/multiwindow-1227/before/multiwindow-rr-ab-initial-a.png), [before secondary](evidence/multiwindow-1227/before/multiwindow-rr-ab-initial-b.png)). Thus the fixed requirement was not a hypothetical atomic-write problem; it was hidden divergent per-window state that users could neither see nor recover through the canonical profile.

### Implemented protection

- `crates/zen-profiles/src/lib.rs:73-119` now makes the process that atomically creates `owner-primary.lock` the sole canonical writer. Additional regular same-profile windows still load the canonical startup snapshot, but are marked `state_read_only` instead of receiving hidden writable session roots.
- `crates/zen-profiles/src/lib.rs:175-218` prevents secondary windows from writing `session.json` or creating/removing the canonical clean-shutdown marker. A primary crash marker therefore cannot be cleared by a read-only survivor.
- `crates/zen-profiles/src/lib.rs:157-172` gives each secondary process separate Servo engine scratch. That scratch never receives `session.json`, is removed after a clean secondary close, and stale scratch is reclaimed only when the same scoped instance slot is reused. This is deliberately separate storage, not shared live cookies/site data.
- Existing session writes remain atomic at `crates/zen-profiles/src/lib.rs:802+`: unique temporary file, write/fsync, rename and parent-directory sync. `crates/zen-ui/src/lib.rs:466-532` also removes a concurrent same-name download race by writing a synced unique temporary file and atomically reserving distinct final names; concurrent losers deterministically advance to non-overwriting numbered paths rather than truncating each other's `.part` file.
- `crates/zen-ui/src/lib.rs:4498-4523` keeps the unsandboxed warning and adds the persistent compact disclosure `Read-only: no saves.` plus expanded details that browser-state changes are unsaved and secondary cookies/site storage are temporary. The warning remains visible; it was not hidden for visual parity.

Focused tests cover exactly-one-writer concurrent opens, canonical snapshot loading without clobbering, separate engine scratch cleanup, clean-shutdown-marker protection, concurrent atomic session JSON writes, and concurrent download writes (`crates/zen-profiles/src/lib.rs:868-1068`, `crates/zen-ui/src/lib.rs:12801+`).

### Exact post-fix two-window validation

The exact final release binary sha256 is `21278e6e548154e774b779ffa106d4d8fb4e97c48dc736f6edf216ecbee57b5a`. The harness ran without `--report-only`, so any failed protection criterion would have exited nonzero. Complete machine evidence is [after report](evidence/multiwindow-1227/after/multiwindow-report.json); every expected fixture URL hit was present (`missing_fixture_hits=[]`). The same-size visual proof shows the secondary now restoring the seeded dashboard and displaying the persistent read-only warning: [after secondary initial](evidence/multiwindow-1227/after/multiwindow-rr-ab-initial-b.png). Its real in-memory interaction is visible in [after secondary interaction](evidence/multiwindow-1227/after/multiwindow-rr-ab-after-interaction-b.png).

| After case | Required result | Evidence |
|---|---|---|
| regular+regular, close A→B | canonical JSON valid; A bookmark/history/workspace persisted; B bookmark/history/workspace absent; no hidden instance session; no scratch; duplicate IDs 0 | PASS |
| regular+regular, close B→A | same required result with reverse close order | PASS |
| regular+private | regular data persisted; private URL absent from canonical tabs/bookmarks/history; no new private profile directory remained | PASS |
| primary SIGKILL while secondary active, replacement primary restarted while survivor stayed open | `restart_primary_owner=true`, `secondary_active_when_restart_started=true`; final valid canonical state contained primary bookmark/history, not secondary bookmark/history; duplicate IDs 0 | PASS |

`protected_read_only_fallback_passed=true`, `hidden_divergent_instances=[]`, `private_leaks=false`, and `leftover_scratch_dirs=[]` in both regular+regular cases. In the crash case the survivor was still open when the replacement acquired primary ownership; closing the read-only survivor did not alter the canonical summary, and the replacement restarted/exited cleanly. Persisted tab IDs remained unique. Matching in-memory IDs can still exist transiently because independent processes start from the same snapshot, but secondary state is never written back, so they cannot become persisted duplicates.

### Remaining honest boundary

This is protective ownership/read-only fallback, not full multi-window synchronization. A secondary window does not observe primary edits made after startup; its tab/workspace/bookmark/history/settings/download-metadata mutations are memory-only and intentionally disappear on close; its cookies and site storage are separate temporary scratch rather than shared live profile storage. Explicitly confirmed download files themselves may be saved in the shared profile download directory because final-name reservation is atomic, but the secondary's download metadata is still not persisted. Full live merge/sync would require a broader conflict-resolution design and is not claimed. The PARITY row therefore remains **PARTIAL**. Containers/contextual identities remain **FAIL** for the unchanged Servo public/private-only storage boundary; private windows remain separate ephemeral buckets.

### Gate validation

- fmt: PASS.
- clippy with warnings denied: PASS.
- ordinary workspace tests: 102 PASS, 0 FAIL (25 ignored engine tests are not counted as ordinary passes).
- selected Servo integration tests: 17/17 PASS, including private storage isolation, container non-isolation repro and persistent storage restart/clear coverage.
- controlled multi-window matrix: PASS as above.
- process lifecycle regression on the same exact binary: 12/12 PASS (1/10/50 tabs × SIGTERM/SIGINT/SIGHUP/SIGKILL), with same-process-group and unrelated-browser sentinels alive in every row; machine data is [lifecycle evidence](evidence/lifecycle-1227-2330/lifecycle-2220.json).
- release build with `--locked`: PASS.
- visual evidence mechanical check: PASS.
- Python helper syntax compilation: PASS.
- package creation/checksum: PASS; archive sha256 `68895321e8d77a383c1fd0de374ddd6c10a1a421f0c91e9fdc684ebbe4ab97fc`; extracted executable byte-identical and launched on Xvfb ([capture](evidence/multiwindow-1227/after/package-smoke-extracted-release.png)).

## Separate-profile contextual identity feasibility (`OWNER-AUDIT-1228-0035-ZEN`)

Starting pushed HEAD was `9d7481c50bb28dd0e7198c5a588a02966c0a74e7`; branch/remote state and the working tree were checked before editing. The gate did not restart completed multi-window work. It used only disposable loopback fixtures and profile roots. No remote browsing, real account, production data, broad process kill, fake per-tab container claim or unsafe sandbox claim was used.

### Engine architecture verdict

The pre-existing same-profile leak remains reproduced by `servo_container_field_does_not_isolate_storage_repro`: two same-origin tabs in one normal Servo runtime share the public cookie/localStorage bucket. Servo creates exactly one public and one private resource/storage pair per runtime (`vendor/servo/servo.rs:1083-1099`). Both resource and storage threads are rooted at that runtime's `opts.config_dir`; web storage reads/writes `localstorage.json` and per-origin databases below it (`vendor/servo-storage/webstorage/mod.rs:214-240`), while persistent client storage uses `clientstorage/default_v1` below it (`vendor/servo-storage/client_storage.rs:673-705`). There is no arbitrary per-webview user-context key in the Servo 0.9 embedding surface. Therefore real per-tab containers are still impossible without an engine rewrite and are not claimed.

A separate browser process/profile is a genuinely different boundary because it owns a distinct Servo runtime and config root. That is the only prototype implemented. It is application-level separation only: because web content is unsandboxed and all profiles run as the same OS user, it is not a security boundary against compromised content or a malicious native-level process. It is not represented as per-tab container isolation.

HTTP cache evidence is deliberately scoped: Servo documents the current HTTP cache as memory-only with on-disk support under development (`vendor/servo/network_manager.rs:52-62`). The controlled probe uses the same cacheable URL for every context and monotonic server tokens; four independent server hits and distinct alpha/default restart tokens show that the separate process/profile runtimes did not share that memory cache. No persistent disk-cache isolation is claimed. IndexedDB beacons reported `unsupported` because the current Servo configuration does not expose `window.indexedDB` to the fixture; IndexedDB support or isolation is not claimed.

### Implemented bounded prototype

- `crates/zen-browser/src/main.rs:15-45` parses `--context NAME` fail-closed: exactly one value is required, empty/flag/path-like, over-32-character or non-ASCII-alphanumeric/`-`/`_` names are rejected, and `--private` cannot be combined with a persistent context (`crates/zen-browser/src/main.rs:60-65`). Unit coverage includes missing/flag/duplicate/path-like/overlength values.
- `crates/zen-browser/src/main.rs:86-95` maps the explicit name to an independently owned `context-NAME` profile root rather than a cosmetic workspace field. Startup logs whether the process is primary writer or secondary read-only (`crates/zen-browser/src/main.rs:96-104`).
- `crates/zen-profiles/src/lib.rs:79-131` reuses the existing atomic ownership model: the first process for a context is the sole canonical writer; additional same-context windows are read-only and use separate engine scratch. `context_name` is decoded once at profile construction (`crates/zen-profiles/src/lib.rs:167-171`, `800-804`), so hyphenated context names are not misparsed from display-instance names.
- `crates/zen-ui/src/lib.rs:3775-3806` exposes a browser-menu/command-palette/Ctrl+Alt+I prototype entry. The fixed UI entry uses context `isolated`; arbitrary names remain explicit CLI-controlled. Persistent separate profiles are disabled from private windows. Ordinary new windows opened inside a context inherit that context instead of silently crossing back to the default profile; explicit private/context actions keep their own mode.
- The window title and expanded warning explicitly call the feature a separate persistent profile prototype, state that all normal tabs inside that window still share it, and state that it is not per-tab container isolation (`crates/zen-ui/src/lib.rs:1088-1095`, `4557-4570`). The compact warning accurately says `Separate profile` and retains `Read-only: no saves` for secondary windows.
- The browser menu width/label were adjusted after visual evidence truncated the word `prototype`; final capture shows the complete label.
- Final self-review also bounded context names to 32 characters after identifying the initially unbounded filesystem-derived input, and corrected multi-window harness window attribution from substring to exact `_NET_WM_PID` equality before accepting regression evidence.

### Controlled exact-binary evidence

The reproducible harness is `scripts/test-context-isolation.py`; its fixture endpoints are in `scripts/fixture_server.py:64-145`. It launches real X11 windows, uses xdotool keyboard/mouse input and writes machine-readable server beacons plus raw profile snapshots. The exact final release binary sha256 is `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`. Complete raw proof is in [context isolation evidence](evidence/context-isolation-1228/context-isolation-report.json); visual proof includes [expanded accurate warning](evidence/context-isolation-1228/context-alpha-warning-expanded.png), [complete menu label](evidence/context-isolation-1228/context-menu-open.png), [UI-created separate-profile prototype](evidence/context-isolation-1228/context-ui-isolated-prototype.png) and [same-context read-only secondary](evidence/context-isolation-1228/context-ui-isolated-secondary-readonly.png).

The exact-binary matrix checks:

| Requirement | Result |
|---|---|
| alpha write sentinel cookie/localStorage | PASS |
| default write sentinel cookie/localStorage | PASS |
| alpha persistence after process restart | PASS |
| default persistence after process restart | PASS |
| no cross-context localStorage or server-cookie auth | PASS |
| same-URL memory-cache probe not shared across process/profile runtimes | PASS |
| simultaneous alpha/default independent primary processes and owner locks | PASS |
| scoped deletion/reset of `context-alpha` removes its state but preserves default | PASS |
| Ctrl+Alt+I/menu prototype entry creates the isolated context | PASS |
| Ctrl+Shift+N inside that context stays in the same context and becomes read-only secondary | PASS |
| Ctrl+Alt+I in a private window does not create a persistent separate profile | PASS |
| private write exists only in memory; restart has no cookie/localStorage; temporary directories removed | PASS |
| graceful browser return codes and all captures | PASS |
| IndexedDB boundary explicitly reported rather than claimed | PASS (`unsupported`) |

Raw snapshots include only synthetic loopback cookie/localStorage values. Profile trees show separate `context-alpha` and `default` engine roots; no hidden cross-profile writes were observed. The prototype does not provide a container picker, per-tab assignment, upstream container semantics, IndexedDB isolation, persistent disk-cache isolation, live synchronization or sandboxing.

### Gate validation

- fmt: PASS.
- clippy with warnings denied: PASS.
- ordinary workspace tests: 104 PASS, 0 FAIL.
- selected Servo integration tests: 17/17 PASS, including the intentional same-profile container non-isolation repro and persistent/private storage boundaries.
- Python helper syntax compilation: PASS.
- controlled separate-profile context isolation matrix on the exact release binary: PASS as above.
- controlled same-profile multi-window regression: PASS on the exact release binary after correcting the harness to exact `_NET_WM_PID` matching; machine proof is [multiwindow report](evidence/multiwindow-1228-0035/multiwindow-report.json).
- process lifecycle regression: 12/12 PASS on the exact release binary; machine proof is [lifecycle report](evidence/lifecycle-1228-0035/lifecycle-2220.json).
- release build with `--locked`: PASS; binary sha256 `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`.
- package creation/checksum/extracted-binary smoke: PASS locally; archive sha256 `33b92c4ee4b21348d8eb2e72f18a882ad68cb3fc159b8c191660b7252a198561`; extracted executable byte-identical and launched on Xvfb ([capture](evidence/context-isolation-1228/package-smoke-extracted-release.png)).
- hosted CI: PASS for exact pushed context-gate HEAD `a6106a98aade9ae226876dac5696c25392b3eaa2`, PR #9 `linux` job `161363841947`.
