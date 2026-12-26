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

Current candidate results before the final commit: formatting passed; clippy passed with warnings denied; 89 ordinary workspace tests passed; all 13 ignored Servo integration tests passed in isolated processes; the release build completed; the packaged archive checksum verified; the packaged `zen` launcher opened a visible blank window (window id `79691777`) and closed cleanly. Exact final command output belongs with the final commit/PR because a commit does not change the already-built binary.

Engine integration coverage includes JavaScript, CSS, input, resize, multiple tabs, private storage isolation, a WPT DOM smoke subset, remote-access denial, invalid TLS, WebSocket gating, beforeunload, fullscreen, theme/zoom, find, file protocol, protocol boundary and persistent storage.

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

## Fresh visual evidence

- [Composed upstream/candidate same-fixture comparison](evidence/closure-2304/upstream-candidate-side-by-side.png)
- [Candidate expanded light 1200x820](evidence/closure-2304/candidate-expanded-light-1200x820.png)
- [Candidate expanded dark 1200x820](evidence/closure-2304/candidate-expanded-dark-1200x820.png)
- [Candidate responsive light 900x680](evidence/closure-2304/candidate-responsive-light-900x680.png)
- [Candidate responsive light 1440x960](evidence/closure-2304/candidate-responsive-light-1440x960.png)
- [Candidate browser menu dark](evidence/closure-2304/candidate-browser-menu-dark.png)
- [Candidate compact hidden chrome](evidence/closure-2304/candidate-compact-light.png)
- [Candidate compact hover reveal](evidence/closure-2304/candidate-compact-hover-light.png)
- [Candidate settings light](evidence/closure-2304/candidate-settings-light.png)
- [Candidate history panel](evidence/closure-2304/candidate-history-light.png)
- [Candidate multiple workspaces](evidence/closure-2304/candidate-multiple-workspaces-light.png)
- [Candidate workspace context menu](evidence/closure-2304/candidate-workspace-menu-dark.png)
- [Candidate workspace delete confirmation](evidence/closure-2304/candidate-workspace-delete-confirm-dark.png)
- [Candidate private window](evidence/closure-2304/candidate-private-window-dark.png)
- [Candidate four-way grid split](evidence/closure-2304/split-grid-four-dark.png)
- [Candidate Shift+Click Glance](evidence/closure-2304/candidate-glance-light.png)
- [Candidate error state](evidence/closure-2304/candidate-error-state-light.png)
- [Candidate remote navigation blocked](evidence/closure-2304/candidate-remote-blocked-dark.png)
- [Candidate tab context menu](evidence/closure-2304/candidate-tab-context-menu-dark.png)
- [Candidate truthful partial media mute](evidence/closure-2304/candidate-tab-muted-dark.png)
- [Candidate custom tab label](evidence/closure-2304/candidate-tab-custom-label-dark.png)
- [Candidate download consent](evidence/closure-2304/candidate-download-consent-dark.png)
- [Candidate download saved status](evidence/closure-2304/candidate-download-saved-dark.png)
- [Upstream appearance reference](evidence/closure-2304/upstream-settings-appearance-light.png)
- [Recorded genuine interaction video](evidence/closure-2304/gui-demo.mp4)

## Benchmark evidence

Raw same-VM JSON and graphs:

- `evidence/closure-2304/benchmark-baseline-r1.json`
- `evidence/closure-2304/benchmark-candidate-r1.json`
- `evidence/closure-2304/benchmark-upstream-r1.json`
- `evidence/closure-2304/interaction-baseline-r1.json`
- `evidence/closure-2304/interaction-candidate-r1.json`
- `evidence/closure-2304/interaction-upstream-r1.json`
- `evidence/closure-2304/hibernation-benchmark-r1.json`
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
