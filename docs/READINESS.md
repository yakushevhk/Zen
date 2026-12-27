# Readiness matrix

Closure audit: `ZEN-PARITY-CLOSURE-2304`. The verified starting point was `yakushevhk/Zen` `main` commit `2462c92fdd1cb721921dd508471fe9b27a42aa69`; the candidate readiness statement is the commit that contains this file. This is still an experimental Linux/X11 browser preview, not a production browser or a drop-in Zen/Firefox replacement.

Statuses: `VERIFIED` only when exercised in this session or by a named controlled test; `PARTIAL` means real but incomplete behavior; `BLOCKED` means an external engine/platform limitation; `UNSUPPORTED` means intentionally absent/out of scope.

| Area | Status | Current verified reality |
|---|---|---|
| Build, release binary and package | VERIFIED | Rust 1.101.0 on Ubuntu 22.04 x86_64; release build completed; release launcher opened the controlled loopback fixture on `DISPLAY=:0`. Package evidence is recorded in `docs/TESTING.md`. |
| Core web fixture behavior | VERIFIED | Controlled loopback navigation, JS execution, forms/input, resize and multiple live tabs pass in `scripts/test-engine.sh`. |
| Browser chrome parity | PARTIAL | Vertical tabs, workspaces, compact/floating sidebar, upstream-informed integrated single-toolbar omnibox, native menu/context menus, split view, Glance, native Home and dedicated searchable settings are real and interactive. Exact upstream animation/density/polish and several advanced flows remain incomplete. See `docs/PARITY.md` and `docs/VISUAL-RESET.md`. |
| Tab and workspace lifecycle | VERIFIED | New/close/reopen/pin/label/duplicate/unload, workspace create/rename/delete confirmation, empty-workspace blank-tab recovery and exact Linux workspace/tab shortcuts were exercised on the release candidate. |
| Split view and Glance | PARTIAL | 2/3/4 live split panes, explicit blank empty-split creation, pick-existing replacement and Shift+Click Glance work. Glance preview interaction, exact upstream temporary-tab staging UX and some popout semantics remain partial. |
| Security boundaries | PARTIAL | Loopback fixture use, invalid-TLS rejection, privileged/file/data scheme boundaries, remote navigation/resource/WebSocket fail-closed gates, private storage isolation, separate persistent profile/window prototype isolation, renderer-crash containment and explicit consented text-only saves pass controlled checks. Per-tab containers remain absent, content is not OS-sandboxed, and the browser must not be used for sensitive/hostile content. |
| Session/crash recovery | VERIFIED | Clean session restore, incomplete-shutdown recovery and renderer crash containment have controlled evidence. Suspended-tab wake is a reload, not full page-state restoration. |
| Performance evidence | VERIFIED | Fresh same-VM 3-run baseline/candidate benchmark JSON is indexed in `docs/BENCHMARKS.md` with median/p95/variance and failed runs separated. No performance winner is claimed. |
| Accessibility and input completeness | PARTIAL | Keyboard shortcuts, focus return and form input are verified; full browser chrome tab order, screen-reader tree, complete clipboard behavior and reduced-motion audit remain incomplete. |
| Platform coverage | BLOCKED | Only Linux x86_64/X11 was available and verified. macOS, Windows and Wayland are not claimed. |
| Production browser surface | UNSUPPORTED | DRM, WebExtensions, Firefox DevTools, sync/account services, automatic updates, upstream Mods/theme system and protected/binary download workflows are not implemented or are externally blocked. |

## Exact verification commands

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/test-engine.sh
cargo build --release -p zen-browser
scripts/package-linux.sh
python3 scripts/benchmark.py --runs 3 --kinds rust --output docs/evidence/visual-reset-1227/benchmark-candidate-3run.json
python3 scripts/test-context-isolation.py --binary target/release/zen --output-dir docs/evidence/context-isolation-1228
python3 scripts/test-final-ux.py --output-dir target/final-ux-1228-v2
```

Repeated baseline/candidate benchmarks used only the loopback fixture server on the same VM; the candidate browser's fail-closed remote gate remained enabled. Historical upstream comparison captures used network isolation where required. The full evidence index and fresh screenshots/video references are in `docs/TESTING.md`; the complete PASS/PARTIAL/FAIL/BLOCKED/UNSUPPORTED control matrix is in `docs/PARITY.md`; final end-to-end release conclusions and the main-integration blocker are in `docs/RELEASE-AUDIT-1228.md`.
