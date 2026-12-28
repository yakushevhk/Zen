# Local validation round — `OWNER-LOCAL-VALIDATION-1228-0334` (2026-12-28)

Owner instruction: do not stop because of hosted CI/runner/billing; run every
build/fmt/lint/test/source-audit/package-smoke/screenshot/end-to-end gate
locally on Devin's machine, preserve exact SHA + command + exit code + raw
logs, treat hosted CI separately as not-run/infra-blocked without claiming
PASS, triage the 30 PARTIAL rows and the 4 RustSec advisories, compare 50-tab
RAM RSS/PSS with process profiling, and only then decide about `main`.

Raw machine-local logs (not committed; `target/` is build output):
`target/local-validation-1228/*.log`, `*.exit`, `*.cmd`. Committed evidence is
referenced inline below.

## Exact inputs

- Base commit: `11dd9bb3350fc670cd234931fead7b1df571fea9` (branch
  `devin/1798323443-zen-parity-closure`, PR #9) plus this round's working
  changes; the exact validated tree is the commit that references this file.
- VM: Ubuntu 22.04.5, kernel 6.8.0-1060-aws, 8 logical CPUs, ~32 GiB RAM,
  rustc/cargo 1.101.0.
- Release binary sha256: `9f3485fc0e7369f2f8fceb9e83e4591afb1225e9730e27520cda1746feea00ad`
  (`target/release/zen`, built with `cargo build --release --locked -p zen-browser`, exit 0).

## Gate results (local, exact commands in `*.cmd` beside each log)

| Gate | Command (abbreviated) | Exit | Evidence |
|---|---|---:|---|
| fmt | `cargo fmt --all -- --check` | 0 | `fmt.log` |
| clippy | `cargo clippy --workspace --all-targets --locked -- -D warnings` | 0 | `clippy.log` |
| workspace tests | `cargo test --workspace --locked` | 0 | Historical run: 105 passed, 0 failed (incl. new `keyboard_input_prefers_open_glance_over_opener_tab`); current audit-fix count is 116 passed / 25 ignored |
| cargo check workspace | `cargo check --workspace --locked` | 0 | `cargo-check-workspace-security-2.log` |
| release build | `cargo build --release --locked -p zen-browser` | 0 | `release-build.log` |
| Servo integration | `bash scripts/test-engine.sh` (17 selected `--ignored` tests) | 0 | `engine-tests.log` — 17/17 passed |
| Glance interaction E2E | `python3 scripts/test-glance-interaction.py` | 0 | `evidence/glance-interaction-1228/glance-interaction-report.json` — 4/4 checks |
| 50-tab process profile | `python3 scripts/profile-50tab-processes.py` | 0 | `evidence/process-profile-1228/process-profile-50tab.json` |
| context isolation regression | `python3 scripts/test-context-isolation.py` | 0 | 21/21 checks passed on the exact new binary; committed copy `evidence/context-isolation-1228-0334/` |
| lifecycle regression | `python3 scripts/test-process-lifecycle.py --binary target/release/zen` | 0 | 12/12 cases passed (SIGTERM/SIGINT/SIGHUP/SIGKILL x 1/10/50 tabs, sentinels survived); committed copy `evidence/lifecycle-1228-0334/` |
| multiwindow regression | `python3 scripts/test-multiwindow.py` | 0 | matrix passed on exact binary sha256 `9f3485fc...` (recorded inside the report); `private_leaks: false`, `protected_read_only_fallback_passed: true`; committed copy `evidence/multiwindow-1228-0334/multiwindow-report.json` |
| cargo audit | `cargo audit --json` | 1 (expected: 1 unresolved advisory) | `cargo-audit-after-dependency-fixes.json` |
| package | `bash scripts/package-linux.sh` | 0 | `package.log`; archive sha256 `e6e4ba4f9d24b91e9de4efa87f3e9a1cc7ecb6935a4be0d3b19380832cede056` |
| package smoke | `bash scripts/test-package-smoke.sh target/artifacts/zen-rust-linux-x86_64.tar.xz` | 0 | extracted binary byte-identical, docs present, Xvfb launch + capture passed |


## What this round changed

1. **RustSec triage and fixes** — full detail in
   [SECURITY-DEPENDENCIES-1228.md](SECURITY-DEPENDENCIES-1228.md). Three of four
   advisories are genuinely fixed in the dependency tree (`cookie 0.16.2` removed
   with the vestigial webdriver dependency, `libsqlite3-sys` raised to the fixed
   0.41.0 through a vendored `rusqlite 0.38.0` pin, `zbus 6.8.0`→`6.9.0`).
   `zbus 5.19.0` remains as a precisely documented upstream-blocked advisory
   (no zbus-6 release exists for the AT-SPI/accessibility stack; verified
   against the latest published `accesskit_unix 0.24.2` and `atspi 0.30.0`).
2. **Glance interaction** — mouse down/up/right-click, wheel scroll (pixel/line
   correct), keyboard input targeted at the open preview, focus-on-mouse-down.
   Validated end-to-end with real X11 input: typing reached the in-preview input
   (0→85 dark pixels in the input region), wheel moved striped content
   (37.3% region diff), a link click navigated the preview itself to
   `second.html` (captured in `05-glance-navigated.png`). PARITY rows 58/59
   updated honestly; both remain PARTIAL for the documented remaining gaps.
3. **PARTIAL triage** — all 30 rows classified in
   [PARTIAL-TRIAGE-1228.md](PARTIAL-TRIAGE-1228.md): 12 engine/platform-bound at
   their remaining gap, 17 upstream polish, the Glance rows were the actionable
   in-scope gap and were fixed.
4. **50-tab process profile** — per-process breakdown added to
   [BENCHMARKS.md](BENCHMARKS.md): 1 main (1504.9 MiB RSS, 1207 threads) + 50
   uniform content processes (133.2 MiB mean RSS, 38 threads each), total
   8166.7/3315.3 MiB RSS/PSS — consistent with the repeated 3-run medians, so
   no memory regression from this round's changes. The invalid upstream
   single-shot sample is documented as discarded, not reported.

## Main-integration decision input

Per the owner's gate, `main` integration requires absence of known security
blockers. One advisory (`RUSTSEC-2026-0724`, `zbus 5.19.0`, local
availability-only DoS) remains genuinely unresolved and upstream-blocked. This
round does not hide it; the exact decision is recorded in the commit message
and final report.
