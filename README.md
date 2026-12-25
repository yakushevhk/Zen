# Zen Rust (experimental, unofficial)

A native desktop browser written in Rust. Browser chrome is rendered with GPUI/Ely components; web pages are rendered by the Servo 0.9 engine through an embedding adapter. This is an independent experimental project inspired by the UX ideas of Zen Browser. It is **not** the official Zen Browser, does not use upstream Zen branding/assets, and does not claim feature or security parity with Firefox/Zen.

## Current status

The Linux/X11 build is runnable and has been manually exercised against controlled local fixtures and neutral public HTTPS pages. Real navigation, JavaScript, forms, cookies in-memory, multiple live engine tabs, horizontal/vertical/grid split view for up to four pages, drag resizing, workspaces, multi-process windows, private mode, session restore and a set of browser controls work. The current chrome uses a Zen-inspired native GPUI design with client window controls, a compact resizable vertical sidebar, dark/light themes, centered address suggestions, split-pane controls and edge-reveal compact mode; see [docs/DESIGN.md](docs/DESIGN.md). Important engine and product limitations are documented in [docs/PARITY.md](docs/PARITY.md), [docs/SECURITY.md](docs/SECURITY.md) and [docs/TESTING.md](docs/TESTING.md). Treat this as an experimental fixture-only preview, not a production browser: remote HTTP/HTTPS navigations, subresources, fetches and redirect hops are blocked by default while content is unsandboxed, but WebSocket connections are not yet intercepted (see [docs/SECURITY.md](docs/SECURITY.md)), so the network posture is not a complete sandbox.

## Build (Linux)

System packages used on the verified Debian/Ubuntu-like VM include a Rust 1.100 toolchain, clang/lld, pkg-config, CMake/ninja, X11/Wayland development libraries, OpenGL/EGL development libraries, fontconfig, dbus, openssl, sqlite, and GStreamer development packages. Runtime text rendering uses the host fontconfig/system fonts; the verified VM uses the legally redistributable Noto core, CJK, UI and color-emoji packages (SIL Open Font License 1.1) rather than bundling font binaries. Servo's exact upstream requirements change; consult <https://book.servo.org/building.html> when bootstrapping another machine.

```sh
cargo build -p zen-browser
cargo run -p zen-browser -- http://127.0.0.1:8123/browser-test.html
```

Release build:

```sh
cargo build --release -p zen-browser
./target/release/zen https://example.com/
```

Useful flags:

```text
--private                 ephemeral private browser process/profile
--benchmark-tabs N URL    create N live tabs for controlled benchmarks
--content-process TOKEN   internal Servo child-process entry point
```

Environment controls:

```text
ZEN_BROWSER_PROFILE_ROOT=/path   profile root used by tests/benchmarks
ZEN_DISABLE_MULTIPROCESS=1       debug-only single-process engine mode
ZEN_ENABLE_SANDBOX=1             experimental Servo sandbox opt-in (currently unstable on Linux)
ZEN_DISABLE_SANDBOX=1            force sandbox off
RUST_LOG=debug                   verbose logs
```

## Verification

```sh
cargo fmt --all --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

GL/engine integration tests require a real display/GL stack and Servo can initialize global options only once per process, so each ignored integration test must be run in a separate test process:

```sh
DISPLAY=:0 cargo test -p zen-tests tests::servo_engine_loads_js_css_input_resize_and_multiple_tabs -- --ignored --exact
DISPLAY=:0 cargo test -p zen-tests tests::servo_private_storage_is_isolated_from_persistent_profile -- --ignored --exact
DISPLAY=:0 cargo test -p zen-tests tests::servo_public_wpt_dom_subset -- --ignored --exact
```

or simply:

```sh
scripts/test-engine.sh
```

External benchmark harness:

```sh
cargo build --release -p zen-browser
python3 scripts/benchmark.py --runs 3 --output target/benchmark-results.json
```

See [docs/BENCHMARKS.md](docs/BENCHMARKS.md) for methodology and measured results.

Package and smoke-test a Linux artifact:

```sh
scripts/package-linux.sh
(cd target/artifacts && sha256sum -c zen-rust-linux-x86_64.tar.xz.sha256)
mkdir /tmp/zen-install-smoke
tar -C /tmp/zen-install-smoke -xJf target/artifacts/zen-rust-linux-x86_64.tar.xz
/tmp/zen-install-smoke/zen-rust-linux-x86_64/zen https://example.com/
```

The artifact is a Linux x86_64 executable built/tested on the local Debian/Ubuntu-like VM; it is not claimed to be a portable or production installer.

## Documentation

- [Architecture](docs/ARCHITECTURE.md)
- [Design tokens, component coverage and design-review loops](docs/DESIGN.md)
- [Feature and Zen parity matrix](docs/PARITY.md)
- [Security model and limitations](docs/SECURITY.md)
- [Manual/automated test evidence](docs/TESTING.md)
- [Benchmarks](docs/BENCHMARKS.md)
- [Dependency license inventory](docs/DEPENDENCY-LICENSES.md)
- [Changelog](CHANGELOG.md)

## License

Project code is MPL-2.0. Servo is MPL-2.0. The repository vendors `servo-script` for narrowly scoped embedder-control focus/blur and vector-favicon completion fixes, `servo-fonts` for a narrowly scoped Linux CJK punctuation fallback fix, and `servo-storage` for persistent normal client storage plus memory-only temporary client storage; the patches and provenance are described in [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md). GPUI, Ely components and all other dependencies retain their own licenses; see the inventory above. Upstream Zen Browser is Firefox-based MPL-2.0, but no closed upstream assets or proprietary identity are copied here.
