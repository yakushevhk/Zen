# Zen Rust (experimental, unofficial)

A native Linux browser prototype written in Rust. Browser chrome uses GPUI/Ely; pages are rendered by Servo 0.9. The project is inspired by Zen Browser workflows, but it is **not** the official Zen Browser, uses no upstream branding/assets, and does not claim production or security parity with Zen/Firefox.

![Upstream Zen and Zen Rust on the same controlled fixture](docs/evidence/visual-reset-1227/side-by-side-normal-1200x820.png)

![Native home and library surface](docs/evidence/visual-reset-1227/candidate-home-dark-1200x820.png)
![Dedicated native settings surface](docs/evidence/visual-reset-1227/candidate-settings-dark-1200x820.png)

## Current closure status

`ZEN-PARITY-CLOSURE-2304` compared the candidate with upstream Zen Browser stable 1.28b on controlled loopback fixtures. The complete honest control matrix is in [docs/PARITY.md](docs/PARITY.md): **49 PASS, 30 PARTIAL, 0 FAIL, 7 BLOCKED, 6 UNSUPPORTED across 92 rows** at the time this file was written.

Implemented and interactively exercised features include vertical tabs, pinning, custom tab labels, media-element muting, duplicate/reopen/unload, workspaces with create/edit/delete confirmation (focused name field and bounded dialogs), compact mode that truly hides the sidebar until edge hover, a floating sidebar, upstream-informed integrated single-toolbar omnibox with two-character tab/bookmark/history suggestions, command palette, typed local history/bookmarks/downloads library, Ctrl+D bookmark name/folder editor, native Home/New Tab, 2/3/4-pane split view with explicit empty-split creation and pick-existing replacement, Shift/Ctrl/Alt-configurable Glance with backdrop-click close and automatic pinned/essential cross-origin links, private windows, a clearly labelled application-level separate persistent profile/window prototype, atomic session saves with owner-only permissions, rotating backups, corrupt-session quarantine/recovery and a visible recovery notice, one-way read-only secondary snapshot refresh, light/dark themes, bounded local structured reader, zoom/find, centered Escape/navigation-aware permission mediation with per-site Forget UI, inline plain-text rendering with explicit menu save, and WCAG-AA subtle-text contrast.

The browser remains experimental. Do not use it for credentials, payments, personal data or hostile content.

## Verified environment

- Ubuntu 22.04.5 LTS, Linux 6.8.0-1060-aws, x86_64, X11
- `rustc 1.101.0 (4fe83d837 2026-12-22)`, `cargo 1.101.0`
- Servo 0.9 with the repository's documented narrow vendored patches
- Candidate release binary size about 154 MiB; exact audited candidate binary sha256 `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`. The package archive checksum is generated beside the artifact as `zen-rust-linux-x86_64.tar.xz.sha256`; the exact final digest is reported externally with the release audit because embedding the archive hash inside packaged documentation would be self-referential

System packages used on the verified VM include clang/lld, pkg-config, CMake/ninja, X11/Wayland development libraries, OpenGL/EGL development libraries, fontconfig, dbus, openssl, sqlite and GStreamer development packages. Consult <https://book.servo.org/building.html> when bootstrapping another machine.

## Build and run

```sh
cargo build -p zen-browser
cargo run -p zen-browser -- http://127.0.0.1:8123/browser-test.html
```

Controlled fixture server:

```sh
python3 -m http.server 8123 --bind 127.0.0.1 -d fixtures
```

Release build and run:

```sh
cargo build --release -p zen-browser
./target/release/zen http://127.0.0.1:8123/browser-test.html
```

Useful flags/environment:

```text
--private                    ephemeral private browser process/profile
--context NAME               separate persistent profile prototype (ASCII letters/digits/-/_ up to 32 chars; incompatible with --private)
--blank                      open a blank window
--little                     open a smaller blank window
--benchmark-tabs N URL       create N live tabs for controlled benchmarks
ZEN_BROWSER_PROFILE_ROOT     profile root used by tests/benchmarks
ZEN_DISABLE_MULTIPROCESS=1   debug-only single-process engine mode
ZEN_ENABLE_SANDBOX=1         experimental unstable Servo sandbox request
ZEN_UNSAFE_ALLOW_REMOTE=1    deliberate remote-network opt-in (off by default)
```

## Verification

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
scripts/test-engine.sh
```

`cargo test --workspace --release --locked` builds 116 ordinary tests across seven executable targets (116 passed, 0 failed, 25 ignored in `zen-tests`); the separate selected ignored Servo engine suite passes 17/17 tests in isolated processes/display. The ordinary tests were executed as unprivileged user `hermes` so the permission-denial regression is meaningful. Fresh audit-fix evidence and exact command results are indexed in [docs/TESTING.md](docs/TESTING.md). The committed Python harnesses need optional `psutil`; see `scripts/requirements.txt` for a non-global venv install.

Package:

```sh
scripts/package-linux.sh
(cd target/artifacts && sha256sum -c zen-rust-linux-x86_64.tar.xz.sha256)
```

The artifact is a Linux x86_64 executable built on the local VM, not a portable production installer.

## Benchmarks

Same-VM controlled-loopback measurements compare the initial baseline, this candidate and upstream Zen only under matched fixture conditions. Results, methodology and raw JSON are in [docs/BENCHMARKS.md](docs/BENCHMARKS.md). No performance winner is claimed from the closure data.

## Documentation

- [Feature/control parity matrix](docs/PARITY.md)
- [Readiness summary](docs/READINESS.md)
- [Security model and limitations](docs/SECURITY.md)
- [Manual/automated test evidence](docs/TESTING.md)
- [Owner full audit](docs/AUDIT-1227.md)
- [Final end-to-end release audit](docs/RELEASE-AUDIT-1228.md)
- [Capability/control trace](docs/FINAL-TRACE-1228.md)
- [Benchmarks](docs/BENCHMARKS.md)
- [Architecture](docs/ARCHITECTURE.md)
- [Design notes](docs/DESIGN.md)
- [Dependency license inventory](docs/DEPENDENCY-LICENSES.md)
- [Changelog](CHANGELOG.md)

## Security and known limitations

Content processes are separate OS processes but are **not meaningfully sandboxed** on Linux; remote network access is therefore fail-closed by default and restricted to loopback/local fixtures unless explicitly unlocked for a test launch. Invalid TLS is rejected without an override. Text-document saving requires explicit consent, is path-restricted and never executes downloaded content.

Not claimed as working: OS sandboxing, DRM, WebExtensions, Firefox DevTools, per-tab container isolation, bidirectional synchronized multi-window state/conflict merging (only one-way read-only secondary refresh is implemented), complete media/codec playback, Servo web-content accessibility-tree integration, binary download attribution, upstream sync/account services, automatic updates, macOS, Windows or Wayland. See [docs/SECURITY.md](docs/SECURITY.md) before running anything beyond controlled fixtures.

## License

Project code is MPL-2.0. Servo is MPL-2.0. The repository vendors narrowly scoped Servo patches documented in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). GPUI, Ely components and other dependencies retain their own licenses; see [docs/DEPENDENCY-LICENSES.md](docs/DEPENDENCY-LICENSES.md).
