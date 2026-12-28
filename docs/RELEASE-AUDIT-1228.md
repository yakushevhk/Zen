# Final end-to-end release audit (2026-12-28)

Scope: `OWNER-FULL-MAIN-1228-0038-ZEN`, after completing `OWNER-AUDIT-1228-0035-ZEN`. This is a finite release-readiness audit of the Linux/X11 unsafe/local preview only. It is not a production-browser certification, not a real-site compatibility claim and not a security-boundary claim.

## Exact audited inputs

- audited branch: `devin/1798323443-zen-parity-closure`, PR #9
- pre-final-audit branch HEAD: `a6106a98aade9ae226876dac5696c25392b3eaa2`
- current `origin/main` / merge base during review: `2462c92fdd1cb721921dd508471fe9b27a42aa69`
- final audit commit: the commit that contains this file; its exact SHA and post-push CI run are reported externally in the PR/session because a file cannot truthfully embed the hash or future CI result of its own commit
- upstream visual reference: Zen Browser stable 1.28b, binary `Version=1.28b`, `BuildID=20261222114315`; upstream source tag `1.28b` commit `05e2b84a651c98e16c7e5d574d32bd69c0efd009`
- candidate release binary sha256: `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`
- package archive sha256: generated beside the artifact and reported externally for the exact final package; it is not embedded in the archive because that would be self-referential

The exact final commit can differ from the pre-final-audit HEAD only because this audit adds documentation/test-harness evidence; no product Rust behavior was changed after the binary hash above was built; the final audit changed documentation, test/packaging/CI helper files and one stale source comment only.

## Capability/control inventory and trace

`docs/FINAL-TRACE-1228.md` is the controlled inventory. It lists visible control surfaces, all registered keybindings and every one of the 92 `docs/PARITY.md` rows with source implementation, real end-to-end entrypoint and evidence/limitation. The matrix deliberately distinguishes controls actually re-exercised in the final UX matrix from bindings that are registered but rely on earlier controlled evidence; it does not convert registration alone into a PASS.

## Full diff and ancestry review

Review basis: `git diff origin/main...HEAD` with merge base `2462c92fdd1cb721921dd508471fe9b27a42aa69`.

Final candidate diff after cleanup: 472 files, 65,316 insertions and 3,596 deletions versus `origin/main`; grouped as 376 evidence files, 57 vendor files, 13 scripts, 10 docs, 8 crates, 4 root files, 3 fixtures and 1 workflow file. `origin/main` is both the merge base and current remote main, so the candidate is 13 commits ahead and 0 behind with no integration conflict.

No `target/`, temporary files, core dumps, real credentials, private keys, test account data or unrelated generated build output were found. High-confidence secret scan over all 472 final changed file paths found zero hits. Evidence PNG/MP4/JSON/log files are intentional raw proof requested by the owner, not build artifacts. The large vendored Servo crates are intentional because `[patch.crates-io]` requires complete crates; their narrow patch provenance is documented in `docs/ARCHITECTURE.md` lines 66-76.

Dependency changes are limited to Linux process-signal support (`libc`, `signal-hook-registry`) and Servo patch provenance. The pending upstream Zen `dev` branch was inspected at `ea3281aa0c0977eeb5dd70ede4899f67fccfe8b4` (9 commits after 1.28b). Those commits concern telemetry pings, fullscreen tab rebuilding, extension overflow styling, macOS corners, Little Zen extension tabs, unloaded-window history, crash/update unpinned-tab retention, URL-bar deletion and welcome-video size. They were not incorporated: this repository is an independent Rust/Servo implementation, not a source patch series on upstream Zen, and importing them wholesale would be unrelated/unreviewed work. Relevant behavioral gaps remain represented as PARTIAL/BLOCKED rows rather than hidden.

## Architecture, error handling and data ownership review

- Crate boundaries and engine ownership are documented in `docs/ARCHITECTURE.md` lines 3-20.
- Session state uses primary-writer ownership, read-only secondary fallback, unique temporary files, write/fsync, atomic rename and parent-directory sync (`docs/ARCHITECTURE.md` lines 21-25; implementation in `crates/zen-profiles/src/lib.rs`).
- Separate-profile contexts are real independently owned profile roots/processes, not per-tab containers and not an OS security boundary (`docs/ARCHITECTURE.md` line 25).
- Signal cleanup uses an async-signal-safe byte write plus bounded normal shutdown; orphan cleanup is exact parent/child ownership and intentionally does not broad-kill process groups (`docs/ARCHITECTURE.md` lines 44-50; implementation in `crates/zen-browser/src/main.rs` lines 195-321).
- Hidden tab surfaces are reduced and hibernation is opt-in because page state cannot be honestly preserved (`docs/ARCHITECTURE.md` lines 52-60).
- Actual unsafe Rust is concentrated in Linux signal/process handling (`crates/zen-browser/src/main.rs`) and GL context creation/readback (`crates/zen-engine/src/rendering.rs`); there is no broad unsafe browser-state layer.
- Production panic paths are limited. Most `unwrap`/`expect` uses are tests or invariant construction; no TODO/FIXME item in first-party product source is represented as completed functionality. The only TODO/FIXME matches under first-party-controlled test fixture content are upstream WPT harness comments, not product work items.

Known architectural debt, not hidden: `crates/zen-ui/src/lib.rs` is a 13k-line browser-chrome monolith. It is tested and bounded here, but long-term maintainability is weaker than the crate boundary ideal. Splitting it would be a large refactor and was not safe or necessary for this finite gate.

## Security, privacy and dependency audit

The product remains an explicit unsafe/local preview:

- content processes are separate OS processes but are not meaningfully sandboxed;
- remote network access is fail-closed by default; controlled verification used owned loopback fixtures only;
- invalid TLS has no override; privileged/file/data scheme boundaries are enforced;
- private windows use memory-only engine storage and ephemeral profiles;
- separate persistent profiles are application-level separation only, not protection from compromised unsandboxed content running as the same OS user.

`cargo audit` was run against the locked dependency tree and raw JSON is committed at `docs/evidence/final-ux-1228/cargo-audit-2026-12-27.json` (sha256 `d09f0420d81df94a77173584c8ce65f08d96e8a01b24d2a3abb7d20f1e93c0fb`). It exits nonzero with 4 vulnerability advisories and 12 unmaintained-crate warnings.

| Advisory | Locked package/path | Triage for this scoped preview | Gate result |
|---|---|---|---|
| RUSTSEC-2026-0594 | `cookie 0.16.2` via `webdriver 0.54.0` | The vulnerable private-cookie feature is not enabled: `cargo tree --locked -e features -p webdriver` shows no enabled cookie feature. Still, the vulnerable crate version remains in the dependency tree and no compatible `webdriver` release uses fixed cookie 0.18. | unresolved upstream advisory |
| RUSTSEC-2026-0459 | `libsqlite3-sys 0.36.0` via `rusqlite 0.38.0`/`sea-query-rusqlite 0.8.0` in Servo storage/network | Requires a crafted local SQLite database/WAL. The controlled release scope uses owned synthetic profiles and forbids sensitive/hostile content, but Servo uses the bundled vulnerable SQLite and the dependency chain cannot be upgraded without replacing upstream Servo dependency versions. | unresolved upstream advisory |
| RUSTSEC-2026-0724 | `zbus 5.19.0` via GPUI/accesskit/ashpd/atspi/oo7/Servo Linux integration | Local malicious D-Bus peer can cut the program off from D-Bus; availability impact, not a demonstrated browser data-loss exploit. zbus 5 remains required by multiple pinned upstream dependencies and has no fixed 5.x advisory path. | unresolved upstream advisory |
| RUSTSEC-2026-0724 | `zbus 6.8.0` via `notify-rust` | Same local D-Bus availability issue. zbus 6.9 exists, but updating only this copy would not resolve zbus 5 or the other advisories, so it was not worth invalidating the exact verified binary for a partial cosmetic reduction. | unresolved upstream advisory |

Because the owner instruction says not to integrate if a security advisory is unresolved, these advisories are a hard main-integration blocker even though their practical exploitability in the explicitly unsafe/local controlled scope is limited or non-applicable as described above. They are not represented as fixed.

Unmaintained warnings are inherited transitive dependency risk (`bincode`, `chrono`, `paste`, `ttf-parser`, several `unic-*`, and zbus 5 support crates). They are warnings rather than vulnerabilities, but they reinforce that this is not production-ready. The dependency license inventory contains 1,168 package rows matching the 1,168 `[[package]]` entries in the locked `Cargo.lock`; no row has an empty/unknown license field. (This corrects the earlier 1,169 count wording.)

## UX/reference validation

The exact final UX harness is `scripts/test-final-ux.py`; committed results are in `docs/evidence/final-ux-1228/final-ux-report.json` (sha256 `e7296de0b9053f6ee6203bcf128cf6ebef2d96df3f5addabe25d64099773620d`). It passed all 31 checks on exact candidate binary sha256 `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`.

- Same owned loopback dashboard in upstream and candidate at 800x600, 1024x768 and 1440x900, dark and light; all window geometries matched requested sizes.
- Candidate light mode was reached through the real browser-menu theme control at every size; fallback seeding was not needed in the passing run.
- Real input matrix passed for browser menu click, settings Ctrl+comma, command palette Ctrl+Shift+A, find Ctrl+F, bookmarks Ctrl+B, history Ctrl+Shift+H, downloads Ctrl+Shift+Y, new tab Ctrl+T, split Ctrl+Alt+H, unsplit Ctrl+Alt+U, compact Ctrl+S and process survival.
- Comparison composites use only owned screenshots and simple labels on a white frame.

Observed honest visual differences, supporting PARTIAL rather than pixel-parity PASS:

- the candidate always shows the persistent unsandboxed warning strip and flexible omnibox; upstream does not have that warning and collapses the unfocused address representation differently;
- upstream has more polish/animation/density and a smaller control set; candidate has additional explicit safety/settings/download controls;
- at 800x600 the fixture content itself clips horizontally in both browsers; the candidate chrome remains usable but is denser because the mandated warning strip and persistent toolbar consume vertical space;
- browser menus are scrollable when their many controls exceed short viewports; this is intentional nested overflow handling, not full upstream menu parity.

Touch-specific gestures are BLOCKED/unverified: the X11 VM had no touch digitizer or supported touch injection API. Pointer/mouse and keyboard evidence is real, but no touch claim is made.

## Failure, recovery, privacy and ownership validation

| Area | Exact evidence | Result |
|---|---|---|
| Separate profiles/contexts | `docs/evidence/context-isolation-1228/context-isolation-report.json`, sha256 `80244f043722e7f19c77a7179f5cf28f91f8623c8364bda5f09e9c71343e9fe6` | PASS for scoped prototype: 21 checks; cookie/localStorage/memory-cache/browser-state separation across independent processes/roots, restart persistence, scoped deletion, private non-persistence, UI entrypoints and read-only secondary protection. Not per-tab containers; IndexedDB unsupported; cache memory-only. |
| Same-profile multi-window protection | `docs/evidence/multiwindow-1228-0035/multiwindow-report.json`, sha256 `092bbfd9d53cb9c0e6ffa44f8418676da15b0b79fdb3d614be991108d279d7db` | PASS for data protection: 4/4 cases; primary sole writer, read-only secondary, no hidden divergent state, no duplicate persisted tab IDs, no private leakage. Live synchronization remains absent/PARTIAL. |
| Process lifecycle | `docs/evidence/lifecycle-1228-0035/lifecycle-2220.json`, sha256 `a66dd73728d741095b46a94c948cb39db80159137bc191339a1e37039c17ee86` | PASS for bounded scoped behavior: 12/12 cases across 1/10/50 tabs and SIGTERM/SIGINT/SIGHUP/SIGKILL; owned children cleaned, sentinels survived. SIGKILL cannot flush unsaved state and remains an explicit boundary. |
| Session/crash recovery | engine integration tests plus prior exact-binary captures | PASS for controlled clean/crash-marker flows; suspended tabs are lazy reloads, not full state restoration. |
| Downloads | prior exact-binary audit2030 evidence | PASS for supported explicit text saves: cancellation writes nothing; uncancelled save byte-exact. Binary attribution remains BLOCKED. |

## Scale and performance validation

Raw final benchmark: `docs/evidence/final-ux-1228/final-benchmark-1228.json`, sha256 `3e136e42631e2b0837a7894ab677fbaecfe76cda0396c7c2aa9721910395f979`. Three independent runs per row, zero failed runs, controlled loopback only. Full median/p95/variance tables are in `docs/BENCHMARKS.md`; key exact medians:

| Browser/metric | Cold startup ms | Warm startup ms | 1-tab peak RSS/PSS MiB | 10-tab peak RSS/PSS MiB | 50-tab peak RSS/PSS MiB | 50-tab idle CPU % | Processes 1/10/50 |
|---|---:|---:|---:|---:|---:|---:|---|
| candidate | 193.0 | 253.3 | 490.6/413.0 | 1902.6/959.1 | 8201.9/3350.3 | 0.96 | 2/11/51 |
| upstream Zen 1.28b | 1237.3 | 1228.8 | 1610.8/716.0 | 3072.3/1396.3 | 5775.7/4033.2 | 50.92 | 13/22/22 |

These are not winner claims. The candidate uses one content process per live controlled tab in default mode, while upstream pools/unloads processes; upstream retained much higher idle CPU in this exact run set. The candidate's 50-tab default scale is memory-heavy but completed all runs without failure on the 32 GiB VM. Scroll CPU medians were close (candidate 54.54/58.58/53.47 at 1/10/50 tabs; upstream 56.13/53.37/53.53), but scroll CPU is synthetic input CPU, not frame latency. Warm timings are same-profile reused launches only.

## Reproducible verification and exact checks

Local exact checks for the audited binary/source before final audit docs:

| Check | Result |
|---|---|
| `cargo fmt --all --check` | PASS |
| `cargo clippy --workspace --all-targets -- -D warnings` | PASS |
| `cargo test --workspace` | PASS, 104 ordinary tests (historical release audit; current audit-fix tree has 116 ordinary tests) |
| selected Servo integration suite `scripts/test-engine.sh` | PASS, 17 ignored integration tests in isolated processes |
| Python helper compile | PASS for lifecycle/multiwindow/context/final-ux/fixture scripts |
| locked release build | PASS |
| package build and `sha256sum -c` | PASS |
| extracted package byte identity + Xvfb smoke | PASS |
| multiwindow harness | PASS |
| context-isolation harness | PASS, 21 checks |
| lifecycle harness | PASS, 12/12 |
| final UX harness | PASS, 31 checks |
| hosted CI for pre-final exact product HEAD `a6106a98...` | PASS, PR #9 `linux` job `161363841947` |
| hosted CI for final audit commit | reported externally against the exact commit that contains this file; not preclaimed here |

GitHub CI starts from a clean checkout, installs the documented Ubuntu dependencies, uses Rust 1.100.0, runs fmt/clippy/tests/integration/release/multiwindow/context/lifecycle/package smoke and uploads the Linux artifact. That hosted clean run is the reproducible clean-build evidence; the local VM used Rust 1.101.0.

## Final acceptance matrix

The complete row-level matrix remains `docs/PARITY.md`; exact source/entrypoint references are in `docs/FINAL-TRACE-1228.md` lines 104-197.

| Status | Count / 92 | Release interpretation |
|---|---:|---|
| PASS | 49 | Core visible behavior exercised in the candidate or controlled integration evidence. |
| PARTIAL | 30 | Real but incomplete behavior; exact limitations are row-specific and not hidden. |
| FAIL | 0 | No supported-scope row is currently known broken. This is not production parity. |
| BLOCKED | 7 | External engine/platform limitations prevent honest completion/verification. |
| UNSUPPORTED | 6 | Intentionally absent/out-of-scope upstream surface. |

Important boundaries inside that matrix: per-tab containers are not implemented; synchronized multi-window state is absent; accessibility tree, binary download attribution, DevTools, DRM, extensions, true audio-session mute, print/PDF/save-page and non-Linux platforms are not claimed. Touch gestures and complete reduced-motion behavior are unverified. PASS rows must be read within the Linux/X11 unsafe/local preview scope, not as general browser readiness.

## README/release notes accuracy

README and CHANGELOG were audited. Corrections made in this final audit:

- download wording no longer says the menu row is merely disabled; it now accurately distinguishes supported explicit text saves from blocked binary attribution;
- a malformed concatenated changelog bullet was split;
- stale lifecycle wording now distinguishes the corrected candidate signal matrix from the historical defect, and lifecycle evidence paths point to the exact `lifecycle-1228-0035` run;
- stale container wording now distinguishes the later separate-profile partial boundary from still-absent per-tab containers;
- the final UX harness is included in CI Python syntax validation and shell helpers are syntax-checked;
- the final UX harness refuses to delete a pre-existing output directory unless it carries the harness-owned marker, removing a test-script data-loss footgun;
- the package manifest now includes the changelog, final trace/audit and dependency-license inventory, missing packaged documentation is a hard error rather than silently ignored, and package smoke asserts those shipped docs exist;
- self-referential final package hashes are not embedded in packaged documentation; exact hashes are generated beside artifacts and reported externally;
- Cargo extraction-marker files `.cargo-ok` were removed from vendored crates as generated junk; upstream crate `.cargo_vcs_info.json` metadata remains intentionally because it is part of the published crate archives;
- the final capability trace and final UX evidence are committed.

The README already states experimental/unofficial scope, unsafe/local preview, the exact binary hash plus externally reported artifact checksums, supported flags, 49/30/0/7/6 matrix counts, 104+17 validation counts and non-claims for sandboxing, DRM, extensions, DevTools, per-tab containers, synchronized multi-window state, media, accessibility, binary attribution, sync/updates and non-Linux platforms.

## Main-integration decision

Do **not** integrate to `main` in this state. The hard blocker is the unresolved RustSec advisory set documented above, independent of the otherwise green product/CI evidence. The safe integration candidate remains the pushed PR #9 branch at the exact externally reported commit; no force-push, deployment or production/publication action is permitted. If upstream fixed dependency releases become available and are integrated with full regression, a later finite gate may re-evaluate main integration.

## Remaining limits

1. Linux/x86_64/X11 only; no macOS, Windows or Wayland claim.
2. Unsafe/local preview only; no production, credential, payment, personal-data or hostile-content use.
3. Servo content is not meaningfully OS-sandboxed; separate profiles are not a security boundary.
4. Per-tab container isolation is absent; only separate persistent profile/window separation is proven.
5. Multi-window protection is not live synchronization.
6. HTTP cache is memory-only; IndexedDB unsupported/default-disabled in the verified configuration.
7. Full platform accessibility tree, touch gestures, screen-reader behavior and complete reduced-motion audit are missing/unverified.
8. DRM, extensions, DevTools, binary download attribution, print/PDF/save-page, sync/accounts, automatic updates and complete media/codec playback are unsupported or blocked.
9. Dependency tree has unresolved RustSec advisories and unmaintained transitive crates documented above.
10. The browser chrome implementation is large and would benefit from a future modular refactor.
