# Testing and closure evidence

This index describes the fresh `ZEN-PARITY-CLOSURE-2304` verification performed from the running release candidate. All web content was controlled synthetic fixture content; no personal data or external account was used. Older evidence in `docs/evidence/` is historical and was not reused as fresh proof.

## Exact automated checks

Run from the repository root on Ubuntu 22.04.5 x86_64 with `rustc 1.101.0 (4fe83d837 2026-12-22)`:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
python3 -m py_compile scripts/test-process-lifecycle.py scripts/test-multiwindow.py scripts/test-context-isolation.py scripts/test-final-ux.py scripts/fixture_server.py
scripts/test-engine.sh
cargo build --release -p zen-browser --locked
scripts/package-linux.sh
(cd target/artifacts && sha256sum -c zen-rust-linux-x86_64.tar.xz.sha256)
scripts/test-package-smoke.sh target/artifacts/zen-rust-linux-x86_64.tar.xz
python3 scripts/test-process-lifecycle.py --binary target/release/zen --output-dir docs/evidence/lifecycle-1228-0035
python3 scripts/test-multiwindow.py --binary target/release/zen --output-dir docs/evidence/multiwindow-1228-0035
python3 scripts/test-context-isolation.py --binary target/release/zen --output-dir docs/evidence/context-isolation-1228
python3 scripts/test-final-ux.py --output-dir target/final-ux-1228-v2
```

Package digests are post-compression metadata: an archive cannot contain the final digest of itself, so the digest recorded here is repository/commit evidence rather than bytes embedded inside that archive.

Current `OWNER-AUDIT-1228-0035-ZEN` results before the final commit: formatting passed; clippy passed with warnings denied; 104 ordinary workspace tests passed; 17 selected ignored Servo integration tests passed in isolated processes; Python helper syntax compilation passed; the locked release build completed; the controlled separate-profile context isolation matrix passed; the controlled same-profile multi-window matrix passed; the 12-case process lifecycle matrix passed; `scripts/package-linux.sh` completed and the generated archive checksum verified with `sha256sum -c`; the extracted packaged executable was byte-identical to the verified release binary and launched successfully on Xvfb. The exact release binary sha256 is `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`. The context-gate packaged archive sha256 was `33b92c4ee4b21348d8eb2e72f18a882ad68cb3fc159b8c191660b7252a198561`; the final audit package digest is generated beside the rebuilt archive and reported externally because embedding the final archive hash inside packaged documentation would be self-referential.

## Process lifecycle validation

The reproducible harness is `scripts/test-process-lifecycle.py`; it requires Python `psutil`, Xvfb, xdotool and ImageMagick and uses only a loopback fixture server. The committed exact-binary run was:

```sh
python3 scripts/test-process-lifecycle.py --binary target/release/zen --output-dir docs/evidence/lifecycle-1228-0035
```

It starts an unrelated one-tab browser using the same executable as a cross-instance sentinel, then starts each test browser in a distinct process group with an additional sentinel intentionally joined to that same group. The full bounded matrix covers SIGTERM, SIGINT, SIGHUP and SIGKILL at each of 1, 10 and 50 live loopback tabs. All twelve cases passed: parent shutdown was bounded, every owned `--content-process` child was gone within the four-second post-parent bound, both sentinel kinds stayed alive, graceful sessions contained the expected 1/10/50 tab counts with the clean-shutdown marker removed, and SIGKILL-seeded pre-existing bookmark data remained present. Full fresh machine evidence is `evidence/lifecycle-1228-0035/lifecycle-2220.json`; the human summary is `lifecycle-2220-summary.txt`; representative pre-signal UI evidence is `lifecycle-2220-term-10-before.png`. The older workspace non-isolation capture remains `evidence/lifecycle-1227/lifecycle-2220-workspace-nonisolation.png`.

SIGKILL remains a boundary rather than a pass claim of graceful shutdown: it cannot be caught, current unsaved in-memory state can be lost, and the content orphan watchdog is only a bounded lifetime backstop. The matrix intentionally checks that already persisted seed data is not corrupted/lost; it does not claim SIGKILL can flush new state.

## Same-profile multi-window persistence validation (`OWNER-AUDIT-1227-2330-ZEN`)

The reproducible harness is `scripts/test-multiwindow.py`; it requires Python `psutil`, Xvfb, xdotool, xprop and ImageMagick and uses only a loopback static fixture server. It seeds an isolated disposable profile with a sentinel tab/bookmark/history record, then uses real X11 mouse motion/clicks and keyboard events in two simultaneous browser windows. The matrix covers regular+regular close order A→B, regular+regular close order B→A, regular+private, and SIGKILL of the primary while the secondary remains active, then restart of a replacement primary while that survivor is still open. Machine evidence is `evidence/multiwindow-1228-0035/multiwindow-report.json`; raw server/window logs and captures are beside it. Earlier pre-fix evidence is preserved in `evidence/multiwindow-1227/before/`, and prior post-fix evidence in `evidence/multiwindow-1227/after/`.

The validated protection is deliberately not live synchronization: the primary process is the sole canonical writer, while secondary same-profile regular windows load the startup snapshot, visibly disclose `Read-only: no saves`, keep mutations memory-only, and use per-process engine scratch. Private windows remain separate ephemeral profiles. The harness verifies valid canonical JSON, no duplicate persisted tab IDs, no private URL leakage, no leftover private profile or secondary scratch directories, primary sentinel persistence across both close orders and crash/restart, and absence of hidden divergent writable instance session state.

Engine integration coverage includes JavaScript, CSS, input, resize, multiple tabs, private storage isolation, pending delayed-navigation stop cancellation, a WPT DOM smoke subset, remote-access denial, invalid TLS, WebSocket gating, beforeunload, fullscreen, theme/zoom, real session-history traversal with page-state preservation, find, file protocol, protocol boundary and persistent storage, container non-isolation and dark-canvas fallback. The script runs a selected regression suite, not every ignored helper/soak test in the crate.

## Separate-profile contextual identity validation (`OWNER-AUDIT-1228-0035-ZEN`)

The reproducible harness is `scripts/test-context-isolation.py`; it requires Python `psutil`, Xvfb, xdotool, xprop and ImageMagick and uses only the controlled loopback server in `scripts/fixture_server.py`. It writes synthetic server-cookie/localStorage sentinels in an explicit `--context alpha` profile and in the default profile, closes and restarts both, reads them simultaneously in independent processes, uses the same cacheable URL with server-side monotonic tokens, deletes only the alpha profile root, verifies default persistence, and checks private write/restart non-persistence and temporary-directory cleanup.

The same harness uses real keyboard/mouse input for UI ownership checks: the browser menu displays the complete `New separate-profile prototype` label, Ctrl+Alt+I creates the fixed `isolated` context window, and Ctrl+Shift+N inside that context remains in the same context and becomes a visibly read-only secondary window rather than crossing to default. Pressing Ctrl+Alt+I in a private window is verified not to create a persistent separate-profile owner lock. Window/process IDs are matched exactly through `_NET_WM_PID`; raw profile snapshots, trees, logs, beacons and screenshots are committed under `evidence/context-isolation-1228/`.

This validates separate persistent profile/window isolation only. It does not validate or claim per-tab containers: all normal tabs in one context window share that profile. Servo's HTTP cache is currently memory-only, so the cache result is process/runtime separation rather than persistent disk-cache isolation. IndexedDB reported unsupported in this engine configuration and is documented as a boundary, not a pass.


## Interactive release-candidate coverage

The following behaviors were manually driven in the running release binary rather than inferred from static UI captures:

- vertical tab open/close/reopen/reorder affordances, pinning, duplicate, custom label and truthful media-element mute state;
- workspace creation, switching, rename and delete confirmation using disposable `Space`/`QA` fixtures;
- compact mode collapse and hover reveal, expanded sidebar and floating/horizontal toolbar states;
- Ctrl+L select-all replacement, typed loopback navigation, back/forward/reload and error pages;
- command palette open/search/close, menu actions, settings dialog, history/private panels and light/dark switching;
- two-pane and four-pane live split view, split resizing and Shift+Click Glance open/close;
- controlled form typing/submission, native select control, text input, zoom/find and keyboard focus;
- private window creation with an ephemeral separate profile;
- remote navigation failure page remaining fail-closed by default;
- explicit text-document download consent, profile-restricted save and non-executed dummy content;
- clean restart/session restoration and prior crash-marker recovery checks.

Not all controls can be proven by a still image; the interaction video and command logs are part of the evidence.

## Post-fix interactive validation

The exact final release binary used for the post-fix pass has sha256 `add4841686d2cc05c0a19144a4b8ce51fa1045c4d934613a2a0bfcbd996f6a22`. It was driven interactively in a fresh disposable profile against loopback fixtures only. The annotated recording is `evidence/closure-2304/gui-demo.mp4`.

The first post-fix validation round found one residual chrome defect: after closing a Glance popout tab, the original tab's content was correct but the omnibox temporarily retained the closed popout URL. That defect was fixed by synchronizing active-tab chrome state, engine focus and the visibility epoch when closing the active tab. The focused final pass on the exact binary above then passed every requested check:

- Glance popout close immediately restored `browser-test.html` in the omnibox without reload, and typing in the original input proved focus returned to the original tab.
- Toolbar/keyboard Back and Forward worked; unique form text survived Back, confirming real Servo session-history traversal rather than a destructive reload.
- Shift+Click opened a live Glance overlay; close and popout were exercised.
- A pinned custom-labeled tab in the default split path rendered live panes without the previous blank pane.
- Native select popup was attached beneath the control; JavaScript prompt input accepted immediate typing without leaking keys to the page.
- Already-rendered unstyled pages repainted dark→light and light→dark without reload, while explicitly colored fixture pages retained author colors.
- Loopback connection-error text was readable; Ctrl+T immediate typing and remote fail-closed behavior remained correct.

Fresh final evidence files are named `final-*.png` in `docs/evidence/closure-2304/`; the full validation recording replaced the older `gui-demo.mp4`. The prior stale-omnibox defect is not hidden: it is documented here as fixed, with `final-glance-popout-close-omnibox-correct.png` proving the corrected state.

## Bounded New Empty Split validation

The broader follow-up empty-split matrix was first validated on release binary sha256 `a481426da1bd244c6e24d57fd5ba77cdde6906b4690df58d03f2f7aa799d193a` with disposable normal/private profiles and loopback fixtures only. The first interactive round exposed a real shortcut defect: upstream's physical Ctrl+Shift+8/`*` chord produced no action because GPUI/Linux removes the Shift modifier from single-character symbol keystrokes. The binding was corrected to GPUI's `ctrl-*` representation of the same physical chord and retested successfully. A later clippy-only collapse of nested `if` syntax required a final rebuild; the final exact binary sha256 `322412f9c1fae4a2ddaf03e541b23decf6fe7227b40330197a6e2fc65c32adf9` then passed a focused fresh-profile keyboard/navigation smoke with no behavioral difference. This is documented as a platform key-normalization detail, not a shortcut conflict.

The validated controlled sequence covered:

- exactly one populated `browser-test.html` fixture tab, physical Ctrl+Shift+8/`*` creating a two-pane split with the original page unchanged and the new blank tab active with an empty focused omnibox;
- typing `second.html` into that blank omnibox, navigating only the blank/right pane while the original/left fixture remained unchanged;
- independent right-pane Back history after onward navigation to `theme-probe.html`;
- live divider resize without blanking either page;
- browser-menu, tab-context-menu and command-palette (`new empty split`) entry points;
- repeated creation up to four panes, deterministic rejection of a fifth pane, no ghost tab, Ctrl+Alt+U unsplit cleanup and real closable blank tabs;
- workspace switching away/back with the split restored in its original workspace and no cross-workspace movement;
- the same physical keyboard creation and split navigation in a disposable `--private` window/context.

Key fresh evidence:

- [Final exact-binary keyboard-created blank split](evidence/closure-2304/empty-split-final-exact-keyboard-empty-split.png)
- [Final exact-binary second fixture beside unchanged original](evidence/closure-2304/empty-split-final-exact-split-second-beside-original.png)
- [Earlier full-matrix keyboard-created blank split with focused empty omnibox](evidence/closure-2304/empty-split-keyboard-created-empty-split-focused-blank.png)
- [Earlier full-matrix second fixture beside unchanged original](evidence/closure-2304/empty-split-keyboard-split-second-beside-original.png)
- [Menu-created blank split](evidence/closure-2304/empty-split-menu-created-empty-split-focused-blank.png)
- [Command-palette query](evidence/closure-2304/empty-split-command-palette-new-empty-split-query.png)
- [Independent history](evidence/closure-2304/empty-split-independent-history-back.png)
- [Resized panes](evidence/closure-2304/empty-split-resized-panes-after-release.png)
- [Four panes](evidence/closure-2304/empty-split-context-menu-created-four-panes.png)
- [Cap rejects fifth pane](evidence/closure-2304/empty-split-cap-no-fifth-pane-status.png)
- [Unsplit cleanup](evidence/closure-2304/empty-split-unsplit-cleanup-real-tabs.png)
- [Workspace split restored](evidence/closure-2304/empty-split-workspace1-split-restored.png)
- [Private keyboard-created split](evidence/closure-2304/empty-split-private-keyboard-created-empty-split.png)
- [Private second fixture beside original](evidence/closure-2304/empty-split-private-split-second-beside-original.png)
- [Recorded keyboard validation](evidence/closure-2304/empty-split-keyboard-demo.mp4)

The implementation intentionally creates a real blank tab. A bounded explicit pick-existing replacement action is now implemented within the same workspace/privacy context and preserves layout/ratio/history; upstream's exact temporary-tab staging UX remains different, so the parity row remains PARTIAL rather than PASS.

## Visual-reset and bounded edge validation

The visual/edge release binary for the preceding `OWNER-FULL-AUDIT-ZEN-1227-1751` gate had sha256 `ba490950f4abe010cfdcee9df981732c65b4964a704ab5b9ee76146a01f71a6e` and packaged archive sha256 `c37433296e37bdaef96c41cfdf21be6e13e98a0879163e1cb1538a4f5ed895d9`. The extracted archive launched successfully in `scripts/test-package-smoke.sh` and painted `docs/evidence/visual-reset-1227/package-smoke-extracted-release.png` on Xvfb. The following captures were taken from that binary on Xvfb with fresh isolated profiles and loopback-only synthetic fixtures; `scripts/check-visual-evidence.py` passed exact-size and painted-warning checks.

- [Upstream/candidate same-fixture comparison](evidence/visual-reset-1227/side-by-side-normal-1200x820.png)
- [Candidate normal dark 1200x820](evidence/visual-reset-1227/candidate-normal-dark-1200x820.png)
- [Candidate normal light 1200x820](evidence/visual-reset-1227/candidate-normal-light-1200x820.png)
- [Candidate normal dark 900x680](evidence/visual-reset-1227/candidate-normal-dark-900x680.png)
- [Candidate normal dark 1440x960](evidence/visual-reset-1227/candidate-normal-dark-1440x960.png)
- [Candidate extreme 320x240](evidence/visual-reset-1227/candidate-edge-dark-320x240.png)
- [Candidate narrow 600x480](evidence/visual-reset-1227/candidate-edge-dark-600x480.png)
- [320x240 compact-rail clamped browser menu](evidence/visual-reset-1227/candidate-edge-menu-dark-320x240.png)
- [Split active-only contextual controls](evidence/visual-reset-1227/candidate-split-active-controls-dark-1200x820.png)
- [Native home with seeded local entries](evidence/visual-reset-1227/candidate-home-dark-1200x820.png)
- [Library seeded with 220 bookmarks/230 history entries](evidence/visual-reset-1227/candidate-library-220-dark-1200x820.png)
- [Library deterministic filter](evidence/visual-reset-1227/candidate-library-filter-dark-1200x820.png)
- [Dedicated settings surface](evidence/visual-reset-1227/candidate-settings-dark-1200x820.png)
- [Focused settings search](evidence/visual-reset-1227/candidate-settings-search-dark-1200x820.png)
- [Bounded local structured reader](evidence/visual-reset-1227/candidate-reader-dark-1200x820.png)
- [Package smoke extracted binary](evidence/visual-reset-1227/package-smoke-extracted-release.png)
- [Short controlled exact-binary visual/edge flow recording](evidence/visual-reset-1227/edge-visual-flow.mp4)

The 320×240 captures are not a claim that this is a pleasant minimum-product layout; they are evidence that the rail compacts, the close control and compact browser menu remain visible, the menu is height-clamped/scrollable rather than clipped off-window, modal/content surfaces stay inside the window and the safety warning remains legible. The warning's compact summary wraps to two lines and its expander exposes full details; it is never removed.

A broad independent validation pass on the immediately preceding binary exercised menus, palette, library, settings, responsive sizes, split, Glance, Back/Forward and compact mode. It exposed two real defects that were fixed before this final binary: keyboard-only Ctrl+L navigation double-typed omnibox text into a focused page input, and compact HideBoth hover duplicated navigation controls. The final exact binary then passed a focused retest: the restored controlled input remained exactly `typed state123`, normal page typing still worked (`typed state123ok`), and compact hover exposed the navigation controls only once. Evidence: [before corrupted state](evidence/visual-reset-1227/validation-back-page-state.png), [fixed state](evidence/visual-reset-1227/validation-back-page-state-fixed.png), [normal web typing after fix](evidence/visual-reset-1227/validation-web-input-normal-typing-fixed.png), [before duplicated compact hover](evidence/visual-reset-1227/validation-compact-hover-reveal.png), [fixed compact hover](evidence/visual-reset-1227/validation-compact-hover-reveal-fixed.png), [final regression recording](evidence/visual-reset-1227/edge-visual-flow.mp4).

Repeated baseline/candidate benchmark JSON for the exact binary is in `evidence/visual-reset-1227/benchmark-baseline-3run.json` and `benchmark-candidate-3run.json`; interpretation is in [BENCHMARKS.md](BENCHMARKS.md).

## Delayed loading, cancellation and final interaction validation (`OWNER-AUDIT-1227-2030-ZEN`)

The exact final release binary sha256 is `277bd1e515a3eb6329924c07ef9e7c6bd1c9aed6af5d58120f29ccd0c185e033`; the packaged archive sha256 is `f69ec2f5e6f9d169d9e848350413cff45d311823c39a4dba732d21f72dd633a6`. The archive checksum verified, the extracted executable was byte-identical to this release binary, and `scripts/test-package-smoke.sh target/artifacts/zen-rust-linux-x86_64.tar.xz` launched it successfully on Xvfb (`audit2030-final-package-smoke-extracted-release.png`). The complete interaction rerun below used that exact binary, a fresh disposable profile, Xvfb `:101` and only the threaded loopback fixture server `scripts/fixture_server.py --port 8124`; no real sites or accounts were used.

Validated on the final binary:

- delayed `/delayed.html?ms=1800` visible loading spinner/stop control: pending capture about 0.71s after Enter, complete capture about 2.30s after Enter (`audit2030-final-loading-pending.png`, `audit2030-final-loading-complete.png`);
- Ctrl+. cancellation about 0.69s after starting the delayed navigation: content stayed on the dashboard, omnibox/tab state rolled back from the typed delayed URL to the still-active dashboard, waiting past the deadline did not replace the page, and Ctrl+R did not revive the cancelled target (`audit2030-final-cancel-rollback-comparison.png`);
- delayed controlled 503 plus Alt+Left/Alt+Right error navigation (`audit2030-final-delayed-error.png`, `audit2030-final-error-back-dashboard.png`, `audit2030-final-error-forward-error.png`);
- download confirmation keyboard focus: visible initial Cancel focus, Tab/Shift+Tab/cycle, Space activation, Enter Save activation, Escape close and focus return proven by PageDown scrolling the underlying document (`audit2030-final-dialog-*.png`); this is GPUI dialog keyboard evidence only, not platform accessibility-tree evidence;
- download cancellation/completion: active preparation was visible at 51%, cancellation produced `Cancelled · 0 bytes · not written` with zero files in the downloads directory; an uncancelled retry completed byte-exactly at 6,291,456 bytes with saved/reference sha256 `84afd9101752a800fa956d094476042c0600736856f3baf18f58ea82cd80c3fa` (`audit2030-final-download-flow-comparison.png`);
- fresh-profile library bookmarks/history/downloads empty states (`audit2030-final-library-*.png`);
- split creation, divider resize, unsplit and original dashboard preservation (`audit2030-final-split-*.png`);
- Glance open/Escape close and typed navigation Back/Forward (`audit2030-final-glance-*.png`, `audit2030-final-navigation-*.png`).

Before evidence for the original defects remains under `audit2030-before-*`; final exact-binary proof uses `audit2030-final-*` so the pre-rollback binary evidence is not confused with the final build. Redundant intermediate pre-final captures were not retained as proof. Recordings: [full final interaction pass](evidence/visual-reset-1227/audit2030-final-interactions.mp4) and [3x copy](evidence/visual-reset-1227/audit2030-final-interactions-3x.mp4).

Honest cancellation caveat: the 6 MiB loopback text download can complete roughly 0.31s after activation, so cancellation is real and was demonstrated, but practical manual cancellation on fast loopback remains marginal. No artificial product delay was added to make it look better.

## Fresh visual evidence

- [Composed upstream/final-candidate same-fixture comparison](evidence/closure-2304/upstream-candidate-side-by-side.png)
- [Final candidate responsive dark 900x680](evidence/closure-2304/final-responsive-dark-900x680.png)
- [Final candidate responsive dark 1280x820](evidence/closure-2304/final-responsive-dark-1280x820.png)
- [Final candidate responsive dark 1440x960](evidence/closure-2304/final-responsive-dark-1440x960.png)
- [Final candidate responsive light 1280x820](evidence/closure-2304/final-responsive-light-1280x820.png)
- [Final Glance popout close omnibox correct](evidence/closure-2304/final-glance-popout-close-omnibox-correct.png)
- [Final original-input focus restored](evidence/closure-2304/final-glance-popout-close-input-focus-restored.png)
- [Final navigation state preserved](evidence/closure-2304/final-navigation-back-state-preserved.png)
- [Final pinned split live panes](evidence/closure-2304/final-split-pinned-custom-label-no-blank.png)
- [Final four-way live grid split](evidence/closure-2304/final-split-grid-four-dark.png)
- [Final attached select popup](evidence/closure-2304/final-select-popup-attached.png)
- [Final prompt immediate focus](evidence/closure-2304/final-prompt-immediate-focus.png)
- [Final dynamic dark theme](evidence/closure-2304/final-theme-dynamic-dark.png)
- [Final dynamic light theme](evidence/closure-2304/final-theme-dynamic-light.png)
- [Final readable neterror](evidence/closure-2304/final-neterror-dark-readable.png)
- [Final remote fail-closed](evidence/closure-2304/final-remote-fail-closed.png)
- [Final browser menu dark](evidence/closure-2304/final-browser-menu-dark.png)
- [Final compact hidden chrome](evidence/closure-2304/final-compact-hidden-dark.png)
- [Final compact hover reveal](evidence/closure-2304/final-compact-hover-dark.png)
- [Final settings dark](evidence/closure-2304/final-settings-dark.png)
- [Final history panel](evidence/closure-2304/final-history-panel-dark.png)
- [Final bookmark added](evidence/closure-2304/final-bookmark-added-dark.png)
- [Final multiple workspaces](evidence/closure-2304/final-multiple-workspaces-dark.png)
- [Final workspace context menu](evidence/closure-2304/final-workspace-menu-dark.png)
- [Final workspace delete confirmation](evidence/closure-2304/final-workspace-delete-confirm-dark.png)
- [Final private window](evidence/closure-2304/final-private-window-dark.png)
- [Final crash-recovery prompt](evidence/closure-2304/final-crash-recovery-prompt-dark.png)
- [Final session restored after incomplete shutdown](evidence/closure-2304/final-session-restored-dark.png)
- [Final tab context menu](evidence/closure-2304/final-tab-context-menu-dark.png)
- [Final truthful partial media mute](evidence/closure-2304/final-tab-muted-dark.png)
- [Final download consent](evidence/closure-2304/final-download-consent-dark.png)
- [Final download saved status](evidence/closure-2304/final-download-saved-dark.png)
- [Recorded genuine interaction video](evidence/closure-2304/gui-demo.mp4)
- [Final exact New Empty Split keyboard smoke](evidence/closure-2304/empty-split-final-exact-keyboard-empty-split.png)
- [Final exact New Empty Split independent navigation](evidence/closure-2304/empty-split-final-exact-split-second-beside-original.png)
- [Recorded New Empty Split keyboard validation](evidence/closure-2304/empty-split-keyboard-demo.mp4)

## Benchmark evidence

Raw same-VM JSON and graphs:

- `evidence/closure-2304/benchmark-baseline-final.json`
- `evidence/closure-2304/benchmark-candidate-final.json`
- `evidence/closure-2304/benchmark-upstream-final.json`
- `evidence/closure-2304/interaction-baseline-r1.json`
- `evidence/closure-2304/interaction-candidate-final.json`
- `evidence/closure-2304/interaction-upstream-r1.json`
- `evidence/closure-2304/hibernation-benchmark-final.json`
- [Memory graph](evidence/closure-2304/benchmark-memory-rss.svg)
- [Startup graph](evidence/closure-2304/benchmark-startup.svg)

Interpretation and exact caveats are in [BENCHMARKS.md](BENCHMARKS.md). The historical closure rows are controlled single-run measurements, not statistically robust performance claims; use the visual-reset 3-run section for the current repeated baseline/candidate comparison.

## Manual security spot checks

- `https://example.com/` from the controlled fixture was blocked by the default remote-navigation policy and produced the disclosed unsafe-preview failure page.
- `http://127.0.0.1:9/` produced an in-page error rather than a browser crash.
- `fixtures/download.txt` required an explicit **Save text document?** confirmation, was written as `download.txt` inside the test profile `downloads` directory with mode `0644`, and was not opened or executed.
- The private window used a separate `Zen Rust Private (experimental)` process/profile and displayed the Private workspace badge.
- The persistent warning strip remained visible because content processes are not OS-sandboxed.

## Final UX/reference validation (`OWNER-FULL-MAIN-1228-0038-ZEN`)

The reproducible harness is `scripts/test-final-ux.py`. It re-executes itself inside a user+network namespace with only loopback, starts Xvfb, serves only the owned `fixtures/visual-dashboard.html`, and compares upstream Zen stable 1.28b with the exact candidate binary sha256 `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`. The committed exact output is `evidence/final-ux-1228/final-ux-report.json`; it passed all 31 checks.

Validated captures cover both upstream and candidate at 800x600, 1024x768 and 1440x900 in dark and light (`compare-*.png`). The upstream synthetic profile used `zen.view.window.scheme` for deterministic dark/light chrome, typed the loopback URL into the omnibox to avoid external-link routing, and had the synthetic developer-mode permission denied; no upstream asset/code was copied. Candidate light mode was first exercised through the real browser-menu theme control in each geometry; no fallback state seeding was needed in the passing run.

The same exact candidate binary then passed a focused interaction matrix with real X11 keyboard/mouse input: browser menu click, Ctrl+, settings, Ctrl+Shift+A command palette, Ctrl+F find, Ctrl+B bookmarks, Ctrl+Shift+H history, Ctrl+Shift+Y downloads, Ctrl+T new tab, Ctrl+Alt+H split, Ctrl+Alt+U unsplit, Ctrl+S compact mode and process survival. Captures are `candidate-interaction-*.png`. These checks prove those entrypoints and visible layout states; they do not claim every registered keybinding was semantically retested in this final matrix. `docs/FINAL-TRACE-1228.md` distinguishes those exercised bindings from registrations that rely on earlier controlled evidence.

No touch-digitizer hardware or supported touch injection API was available on the X11 test VM. Pointer/mouse interaction was real, but touch-specific gestures are not evidenced and must not be claimed.

## Local validation round (`OWNER-LOCAL-VALIDATION-1228-0334`)

Executed locally on 2026-12-28 per the owner's instruction not to depend on hosted CI. Exact commands, exit codes and raw logs are machine-local under `target/local-validation-1228/`; committed evidence is referenced here. Summary doc: [LOCAL-VALIDATION-1228.md](LOCAL-VALIDATION-1228.md).

- Glance interaction: `python3 scripts/test-glance-interaction.py` re-enters a user+network namespace, drives the exact release binary with real xdotool X11 input and verifies with window captures. 4/4 checks passed: shift+click opens the preview, typing reached the in-preview page input, wheel scroll moved the striped content, and a link click navigated the preview itself to `second.html` (`evidence/glance-interaction-1228/glance-interaction-report.json` plus ordered captures `01`..`05`). The first harness run exposed a fixture bug (the scroll-band fixture painted over the fixed input/link after scrolling because of z-index order); the fixture was fixed and the passing run is the one committed.
- 50-tab per-process memory/CPU profile: `python3 scripts/profile-50tab-processes.py` (`evidence/process-profile-1228/process-profile-50tab.json`); interpretation in [BENCHMARKS.md](BENCHMARKS.md).
- Regression suites re-run on the exact new binary: context isolation, same-profile multiwindow matrix and the 12-case lifecycle matrix — results recorded in [LOCAL-VALIDATION-1228.md](LOCAL-VALIDATION-1228.md).

## Known evidence gaps

Accessibility-tree validation, screen-reader behavior, complete reduced-motion audit, touch gestures, DRM, extensions, DevTools, true browser-audio-session mute, binary download attribution, macOS, Windows and Wayland are not evidenced because they are unsupported or externally blocked; see [PARITY.md](PARITY.md) and [SECURITY.md](SECURITY.md).


## Owner audit-fix round (2026-12-28, branch `audit-fixes/go-20261228-1751`)

This follow-up fixes audit findings on a separate branch from exact base
`e33133c496b283dcc6dfa34620dcac0d842aa5ac`; it does not push/merge/deploy or
enable remote browsing. Curated external evidence (raw report, logs, before/
after screenshots and the harness copy) is retained under
`/var/tmp/opencode-go-fixes-20261228-1751/Zen-evidence/`.

Exact local checks on the fix tree:

- `cargo fmt --all -- --check`: PASS.
- Locked release build `cargo build --release --locked -p zen-browser` with
  `CARGO_BUILD_JOBS=2`, local extracted GStreamer pkg-config workaround, and an
  external target: PASS (binary hash/size recorded in the external evidence
  logs).
- `cargo test --workspace --release --locked --no-run`, then each built test
  executable run as unprivileged user `hermes` with isolated HOME/TMPDIR:
  **116 passed, 0 failed, 25 ignored** across `zen-browser` (4), `zen-ui` (27),
  `zen-engine` (11), `zen-profiles` (31), `zen-state` (42), `zen-platform` (1),
  plus `zen-tests` (0 ordinary / 25 ignored) and `engine-bench` (0).
- Selected ignored Servo engine suite (17 tests, same 17 names as
  `scripts/test-engine.sh`) run as `hermes` on Xvfb: **17/17 passed**, 0 failed.
  `setpriv` was used for the unprivileged launch because `runuser` cannot set
  groups inside the outer user namespace.
- `cargo audit --json`: exit 0, **0 vulnerabilities and 12 unmaintained
  warnings**; no ignore file added.
- Independent Xvfb/X11 harness (`harness_fixes.py`, synthetic loopback fixtures
  only) with real xdotool mouse/keyboard and ImageMagick captures: final runtime
  observations and screenshot count are recorded in the external fix report.

Runtime fixes re-probed by real controls include Settings select persistence
(search engine template, Glance trigger, toolbar layout, home page), true
compact hide plus edge reveal, Escape stop-loading (including after navigation
while the omnibox retains focus), Glance backdrop close and automatic
pinned/essential cross-origin Glance, permission Escape/tab-switch/navigation
denial and bounded small-window dialog, workspace autofocus + Enter create,
bookmark Ctrl+D editor, inline plain-text rendering with explicit menu save,
scrollable small-window tab menu, corrupt-session backup restore/quarantine
notice, Ctrl+Tab recency order unit tests, accessible tab stops/roles on custom
rows, subtle-text WCAG-AA contrast, and one-way read-only secondary snapshot
refresh.

Honest boundaries retained: Servo Linux OS sandboxing, per-tab containers,
DRM/media codecs, extensions/DevTools, production security stack, binary
download attribution, full Servo/platform accessibility-tree bridge,
bidirectional live multi-window editing/conflict merging, full Settings or
Library separate-window mimicry, floating URL-bar parity, nested Live Folders
and process pooling remain BLOCKED/UNSUPPORTED or PARTIAL as itemized in the
external 44-row updated audit matrix; they are not claimed fixed.
