# Testing and closure evidence

This index describes the fresh `ZEN-PARITY-CLOSURE-2304` verification performed from the running release candidate. All web content was controlled synthetic fixture content; no personal data or external account was used. Older evidence in `docs/evidence/` is historical and was not reused as fresh proof.

## Exact automated checks

Run from the repository root on Ubuntu 22.04.5 x86_64 with `rustc 1.101.0 (4fe83d837 2026-12-22)`:

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/test-engine.sh
cargo build --release -p zen-browser
scripts/package-linux.sh
(cd target/artifacts && sha256sum -c zen-rust-linux-x86_64.tar.xz.sha256)
```

Current post-fix candidate results before the final commit: formatting passed; clippy passed with warnings denied; 90 ordinary workspace tests passed; 14 selected ignored Servo integration tests passed in isolated processes; the release build completed; `scripts/package-linux.sh` completed and the generated archive checksum verified with `sha256sum -c`; the extracted packaged executable was byte-identical to the verified release binary and launched successfully on Xvfb. Final interactive-validation results are recorded below with the exact final binary hash.

Engine integration coverage includes JavaScript, CSS, input, resize, multiple tabs, private storage isolation, a WPT DOM smoke subset, remote-access denial, invalid TLS, WebSocket gating, beforeunload, fullscreen, theme/zoom, real session-history traversal with page-state preservation, find, file protocol, protocol boundary and persistent storage. The script runs a selected regression suite, not every ignored helper/soak test in the crate.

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
- [Upstream appearance reference](evidence/closure-2304/upstream-settings-appearance-light.png)
- [Recorded genuine interaction video](evidence/closure-2304/gui-demo.mp4)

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

Interpretation and exact caveats are in [BENCHMARKS.md](BENCHMARKS.md). These are controlled single-run rows, not statistically robust performance claims.

## Manual security spot checks

- `https://example.com/` from the controlled fixture was blocked by the default remote-navigation policy and produced the disclosed unsafe-preview failure page.
- `http://127.0.0.1:9/` produced an in-page error rather than a browser crash.
- `fixtures/download.txt` required an explicit **Save text document?** confirmation, was written as `download.txt` inside the test profile `downloads` directory with mode `0644`, and was not opened or executed.
- The private window used a separate `Zen Rust Private (experimental)` process/profile and displayed the Private workspace badge.
- The persistent warning strip remained visible because content processes are not OS-sandboxed.

## Known evidence gaps

Accessibility-tree validation, screen-reader behavior, complete reduced-motion audit, DRM, extensions, DevTools, true browser-audio-session mute, binary download attribution, macOS, Windows and Wayland are not evidenced because they are unsupported or externally blocked; see [PARITY.md](PARITY.md) and [SECURITY.md](SECURITY.md).
