# Benchmarks

## Method and machine

- Machine: `Linux 6.8.0-1060-aws`, `x86_64`, 8 visible CPU cores; VM memory was 32 GiB.
- Browser versions: this repository release build versus upstream Zen `1.28b` Linux x86_64 (`zen.linux-x86_64.tar.xz`).
- Page: `fixtures/browser-test.html` over loopback HTTP, same server/page for both browsers.
- Repetitions: 3 cold+warm process launches and 3 launches at each tab count; tables report median with range.
- `startup` means first externally visible OS window, not content paint. `render beacon` is the controlled page's double-`requestAnimationFrame` loopback callback, an approximation of first rendered content rather than spec-compliant FCP.
- RSS is the sum of the root browser process and every child process. It is not PSS, so shared pages can be counted multiple times; this is intentional because the requested metric was RSS.
- Idle CPU is a 3-second `/proc` CPU-time delta after a 4-second settle. Startup/load CPU is process-tree CPU time from launch to that settle point. Scroll CPU is measured while sending 40 real X11 wheel clicks to the visible window. 100% means one full CPU core, so values may exceed 100%.
- Energy could not be measured: this VM exposes no `/sys/class/powercap` RAPL or battery interface.
- Disk size: Zen Rust release binary 154.1 MiB; upstream Zen extracted installation was about 416 MiB on the same VM (its small launcher binary alone is not comparable). The final redesigned Linux tar.xz is 41.7 MiB.
- Internal frame timestamps are recorded after embedder readback/present; they include the cost of this project's non-zero-copy embedding path. Synthetic input latency includes the JavaScript-evaluation round trip used to observe the DOM change.

## Summary graph

![benchmark comparison](evidence/benchmark-comparison.png)

## External comparison

| Metric | Zen Rust/Servo | Upstream Zen/Firefox |
|---|---:|---:|
| Cold visible window | 113.6 ms (range 108.3–150.6; runs 150.6, 108.3, 113.6) | 1009.4 ms (range 945.3–1155.7; runs 1155.7, 945.3, 1009.4) |
| Warm visible window | 111.8 ms (range 107.6–114.2; runs 111.8, 114.2, 107.6) | 786.7 ms (range 780.6–812.7; runs 780.6, 786.7, 812.7) |
| Cold render beacon | 199.8 ms (range 195.1–270.9; runs 270.9, 195.1, 199.8) | 1555.9 ms (range 1443.3–1738.7; runs 1738.7, 1443.3, 1555.9) |
| Warm render beacon | 198.0 ms (range 195.0–201.6; runs 201.6, 195.0, 198.0) | 1420.6 ms (range 1389.0–1428.8; runs 1389.0, 1420.6, 1428.8) |

| Live tabs | Rust RSS / processes | Upstream RSS / processes | Rust idle/load/scroll CPU | Upstream idle/load/scroll CPU |
|---:|---:|---:|---:|---:|
| 1 | 444.8 MiB (range 444.0–446.1; runs 444.0, 444.8, 446.1) / 2.0 procs (range 2.0–2.0; runs 2, 2, 2) | 1845.1 MiB (range 1845.0–1873.7; runs 1873.7, 1845.1, 1845.0) / 13.0 procs (range 13.0–13.0; runs 13, 13, 13) | 0.7 % (range 0.7–0.7; runs 0.66, 0.66, 0.67) / 18.6 % (range 15.1–25.4; runs 25.4, 15.13, 18.61) / 36.8 % (range 36.5–38.8; runs 36.46, 36.78, 38.78) | 41.4 % (range 41.1–43.5; runs 41.39, 41.06, 43.55) / 146.7 % (range 146.0–149.9; runs 149.93, 146.0, 146.68) / 44.7 % (range 44.4–65.2; runs 44.72, 44.39, 65.24) |
| 5 | 1067.8 MiB (range 1062.6–1075.2; runs 1075.2, 1067.8, 1062.6) / 6.0 procs (range 6.0–6.0; runs 6, 6, 6) | 2739.3 MiB (range 2738.5–2742.7; runs 2742.7, 2739.3, 2738.5) / 20.0 procs (range 20.0–20.0; runs 20, 20, 20) | 0.7 % (range 0.3–2.6; runs 0.66, 2.64, 0.33) / 29.8 % (range 27.1–30.5; runs 30.46, 29.83, 27.1) / 38.1 % (range 35.8–72.6; runs 38.11, 72.6, 35.77) | 47.3 % (range 43.8–48.0; runs 43.84, 48.0, 47.34) / 190.7 % (range 185.0–192.6; runs 192.63, 184.99, 190.71) / 44.7 % (range 43.0–55.9; runs 55.85, 44.73, 43.05) |
| 20 | 3413.7 MiB (range 3411.7–3420.6; runs 3411.7, 3420.6, 3413.7) / 21.0 procs (range 21.0–21.0; runs 21, 21, 21) | 3974.3 MiB (range 3962.2–3977.0; runs 3962.2, 3977.0, 3974.3) / 22.0 procs (range 22.0–22.0; runs 22, 22, 22) | 1.0 % (range 0.7–1.0; runs 0.99, 0.99, 0.66) / 92.2 % (range 81.3–96.7; runs 81.26, 92.22, 96.68) / 37.8 % (range 36.8–38.7; runs 37.75, 36.76, 38.73) | 272.7 % (range 257.2–288.9; runs 272.74, 288.87, 257.2) / 184.9 % (range 184.5–190.1; runs 184.51, 190.06, 184.95) / 45.7 % (range 45.3–54.6; runs 45.71, 54.6, 45.33) |
| 50 | 8118.5 MiB (range 8111.5–8137.1; runs 8111.5, 8118.5, 8137.1) / 51.0 procs (range 51.0–51.0; runs 51, 51, 51) | 2387.9 MiB (range 2150.9–3120.5; runs 2150.9, 3120.5, 2387.9) / 11.0 procs (range 11.0–14.0; runs 11, 14, 11) | 1.0 % (range 1.0–1.3; runs 1.32, 0.99, 0.99) / 203.6 % (range 194.3–230.7; runs 194.32, 230.71, 203.58) / 40.0 % (range 38.4–42.0; runs 42.02, 38.37, 40.01) | 155.9 % (range 151.8–162.6; runs 151.78, 162.56, 155.92) / 160.2 % (range 157.1–164.4; runs 164.45, 157.1, 160.19) / 212.2 % (range 204.9–247.7; runs 212.22, 247.74, 204.88) |

## Visual-redesign regression checkpoint

The redesigned release was measured again with the same machine, fixture, 3-run harness and release profile. The control is the previously published `ab2c716` Linux artifact, re-measured on the same day because display/compositor state can drift; only the binary path differed. Before optimization, the first redesigned measurement regressed scroll CPU to 80.0/115.5/93.2/87.9% at 1/5/20/50 tabs. Profiling the process tree showed the cost in the chrome process, and removing the full-viewport blurred drop shadow reduced a manual same-fixture scroll sample from about 75% to 54% of one core.

| Metric | `ab2c716` same-day control | Redesigned release |
|---|---:|---:|
| Cold visible window | 168.7 ms (range 145.6–200.0) | 124.3 ms (range 123.9–186.5) |
| Warm visible window | 126.3 ms (range 120.7–174.2) | 124.8 ms (range 104.1–156.1) |
| Cold render beacon | 391.2 ms (range 293.8–465.4) | 270.9 ms (range 257.6–335.5) |
| Warm render beacon | 276.2 ms (range 265.2–298.1) | 269.1 ms (range 237.8–343.8) |

| Live tabs | Control RSS / idle / scroll CPU | Redesign RSS / idle / scroll CPU |
|---:|---:|---:|
| 1 | 443.7 MiB / 1.3% / 55.2% | 448.4 MiB / 2.0% / 66.8% |
| 5 | 1074.6 MiB / 2.0% / 59.5% | 1073.3 MiB / 2.0% / 61.8% |
| 20 | 3415.7 MiB / 2.0% / 58.9% | 3420.8 MiB / 2.0% / 68.3% |
| 50 | 8121.0 MiB / 5.3% / 59.9% | 8132.3 MiB / 3.3% / 70.0% |

RSS, process count and startup/render-beacon medians therefore show no redesign regression. Raw scroll CPU remains about 2-10 percentage points higher in three of four rows. The redesigned chrome exposes a roughly 7% larger web pixel viewport at the benchmark window size because the separate browser-wide toolbar was removed; that accounts for much, but not necessarily all, of the remaining difference. This is reported rather than hidden. The 50-tab idle rows are noisy in both directions (the redesign range is 1.98-127.82% with median 3.31%), so idle CPU should not be treated as a precise regression signal.

Raw results: `docs/evidence/benchmark-results-redesign.json` and `docs/evidence/benchmark-results-redesign-control-ab2c716.json`.

## Engine-level Zen Rust measurements

| Metric | Median/range |
|---|---:|
| Engine tab creation | 11.92 ms (range 11.66–32.57) |
| First compositor frame | 32.51 ms (range 26.82–65.81) |
| Load complete | 40.03 ms (range 39.46–69.37) |
| Synthetic input to observable DOM | 55.23 ms (range 37.60–64.84) |
| Preloaded tab show/hide switch to frame | 54.04 ms (range 37.99–55.20) |
| Animated frame interval | 8.98 ms median (range 4.75–38.48, 394 intervals) |

## Optimization checkpoint

Baseline was measured before hidden tabs were marked invisible and reduced to 1×1 rendering surfaces. Same machine, fixture and 3-run harness, but before process-count/scroll metrics were added.

| Live tabs | Baseline RSS | Final RSS | Change |
|---:|---:|---:|---:|
| 1 | 436.6 MiB | 444.8 MiB | +1.9% |
| 5 | 1418.5 MiB | 1067.8 MiB | -24.7% |
| 20 | 5077.4 MiB | 3413.7 MiB | -32.8% |
| 50 | 12425.6 MiB | 8118.5 MiB | -34.7% |

Raw baseline: `docs/evidence/benchmark-results-baseline-pre-visibility.json`.

## P0-I hibernation and render-pipeline checkpoint

Hibernation measurements used the release build on the same Xvfb display, controlled loopback fixture, fresh synthetic profile per run and 3 runs per row. RSS/PSS, file descriptors, threads and CPU are process-tree totals. CPU is again percent of one core. The hibernated policy kept at most eight non-visible live background tabs plus the visible tab, so sizes above eight settle at nine content processes; the live control disables hibernation and keeps all 50 content processes alive. Since the P0 correctness review, automatic hibernation is an explicit user opt-in (default off); these rows were measured with the policy enabled and are labeled "opt-in", while the genuinely-live rows remain a separate non-hibernating baseline. The gate does not change policy mechanics once enabled, so the measurements remain representative of the opted-in policy. The controlled fixture is mostly idle after load, so CPU is a real measurement of this fixture but not a claim about animated/ad-heavy public pages.

| Tabs / mode | RSS p50 | PSS p50 | processes | FDs | threads | idle CPU p50 | settle time p50/p95 | restore latency p50/p95 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 hibernated | 455.2 MiB | 389.1 MiB | 2 | 157 | 119 | 0.33% | 3.053s / 3.054s | n/a |
| 5 hibernated | 1101.6 MiB | 641.5 MiB | 6 | 389 | 359 | 0.33% | 3.569s / 3.570s | n/a |
| 20 mixed: 9 live + 11 suspended | 1809.9 MiB | 950.7 MiB | 10 | 623 | 599 | 0.00% | 5.101s / 5.515s | 75ms / 91ms |
| 50 mixed: 9 live + 41 suspended | 2009.2 MiB | 1151.8 MiB | 10 | 634 | 599 | 0.65% | 7.278s / 8.384s | 78ms / 97ms |
| 50 genuinely live control | 8305.5 MiB | 3344.0 MiB | 51 | 3001 | 3059 | 0.32% | 4.180s / 4.686s | n/a |
| 100 mixed: 9 live + 91 suspended | 2379.4 MiB | 1520.9 MiB | 10 | 683 | 599 | 0.00% | 20.650s / 114.658s | 74ms / 88ms |

At 50 tabs the mixed inactive workload used 75.8% less RSS and 65.6% less PSS than the same-fixture genuinely-live control, with 78.9% fewer FDs and 80.4% fewer threads. Against the earlier redesigned 8132.3 MiB 50-tab RSS checkpoint the reduction is 75.3%, exceeding the 30% target. Memory slope in the genuinely-live 1→5 tab region was about 161.6 MiB RSS per additional tab; in the 50→100 open-then-hibernate region it was about 7.4 MiB RSS per additional tab. The nonzero suspended-tab slope is measured and not presented as ideal; its exact breakdown is not yet proven. It is consistent with allocator/driver/GPU memory retained after the larger initial live-tab peak plus browser metadata, because this benchmark intentionally creates every tab live before hibernating it. Restored-session lazy tabs avoid that initial live peak entirely; one release-mode 20-tab restart evidence run started only the active webview at 448.5 MiB RSS and grew to 676.3 MiB after clicking one sleeping tab (`docs/evidence/ready-p0i-lazy-restart.txt`). This is a single qualitative evidence run, not a 3-run benchmark row. The tradeoff is real: suspended tabs are reloaded rather than truly session-restored, initial creation still peaks at the requested live-tab count before hibernation settles, and closing/restoring many Servo webviews makes the 100-tab settle time much worse than the steady-state memory result (first cold run accounted for the 114.658s p95). Restore latency is click-to-`LoadStatus::Complete` on the loopback fixture, not click-to-first-paint.

Release render-pipeline instrumentation measured the same total 800×600 CSS-pixel workload at 1, 2 and 4 visible panes. Every frame used the direct-BGRA readback path on this Linux desktop-GL/llvmpipe configuration. "Direct" means the embedder requested BGRA and avoided Zen's extra CPU byte swap; the GL driver may still convert internally, so this is not a driver-zero-copy claim. `paint` and readback remain real CPU costs; `present` is small. GPUI atlas upload time is outside the Servo-embedder instrumentation and no zero-copy claim is made.

| Visible panes | viewport per pane | frames | paint/frame | readback/frame | present/frame | readback per Mpx | direct BGRA frames |
|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 800×600 | 36 | 3766µs | 1601µs | 17µs | 3336µs | 36/36 |
| 2 | 400×600 | 70 | 1884µs | 534µs | 13µs | 2226µs | 70/70 |
| 4 | 400×300 | 140 | 2246µs | 515µs | 11µs | 4295µs | 140/140 |

Same-viewport scroll CPU compared this branch with the checksum-verified `v0.2.0-experimental` control binary (`05473c455d2ac1711b71270b16e8e68c90f2a58ce529be7203062e5094e3897a`). Both viewports measured exactly 800×600 CSS pixels in every run. The harness waited for process-count settling, a six-second state-save cooldown and measured pre-scroll CPU at 0.0% before injecting 20 wheel-down and 20 wheel-up events. CPU remains noisy on this 8-core llvmpipe VM, so p95 is reported rather than hidden.

| Tabs | control scroll CPU p50/p95 | current scroll CPU p50/p95 | current-content processes | p50 delta |
|---:|---:|---:|---:|---:|
| 1 | 35.48% / 37.08% | 34.82% / 48.60% | 1 | -0.66pp |
| 5 | 33.82% / 34.46% | 40.09% / 50.91% | 5 | +6.27pp |
| 20 | 38.66% / 41.38% | 41.76% / 46.39% | 9 live + 11 suspended | +3.10pp |
| 50 | 37.12% / 43.72% | 39.40% / 41.42% | 9 live + 41 suspended | +2.28pp |

The honest result is not a clean victory: median scroll CPU is 2.28–6.27 percentage points above the v0.2 control at 5/20/50 tabs, although it is slightly lower at 1 tab and the 50-tab p95 is lower than control. Run-to-run variance is substantial (for example the 1-tab current p95 is one 48.60% outlier while the other two runs were 34.80–34.82%), so these deltas should be treated as a small remaining regression risk rather than proof of a systematic 6% cost. No same-viewport evidence supports the older large regression magnitude, but the small median deltas remain open. A supplementary 5-tab A/B probe compared the same P0-I binary against a temporary forced-RGBA-readback build: direct BGRA's median was 33.05% versus 36.79% for forced RGBA, with overlapping noisy runs (`docs/evidence/ready-p0i-bgra-ab-scroll-probe.json`). That probe supports keeping direct BGRA but is not strong enough to explain the remaining v0.2-control delta.

Raw results: `docs/evidence/ready-p0i-hibernation-benchmark.json`, `docs/evidence/ready-p0i-engine-render-pipeline.json` and `docs/evidence/ready-p0i-same-viewport-scroll.json`.

## Interpretation and limits

- Visible-window startup strongly favors this project because its chrome appears before the engine has painted a page. Use render-beacon rows for a more meaningful comparison, while remembering they are still not spec FCP.
- Servo currently creates separate content processes and separate offscreen rendering contexts for live tabs in this architecture. RSS growth is therefore much steeper than Firefox/Zen's process-sharing and tab-unloading behavior.
- Upstream Zen's 50-tab RSS can be lower than its 20-tab RSS because Firefox reuses processes and unloads/throttles tabs. That is a real architectural difference, not a measurement mistake, although exact scheduling varies run to run.
- The benchmark does not measure personal-account pages, media streaming, DRM, extensions, scrolling on a complex public site, energy, macOS or Windows.
- Raw external results: `docs/evidence/benchmark-results.json`; raw engine results: `docs/evidence/engine-bench-results.json`.

Reproduce with:

```sh
cargo build --release -p zen-browser
DISPLAY=:0 python3 scripts/benchmark.py --runs 3 --output docs/evidence/benchmark-results.json
DISPLAY=:0 cargo run -p zen-tests --bin engine-bench > docs/evidence/engine-bench-results.json
python3 scripts/render-benchmark-report.py docs/evidence/benchmark-results.json docs/evidence/engine-bench-results.json
python3 scripts/bench_hibernation.py --binary target/release/zen --sizes 1,5,20,50,100 --runs 3 --output docs/evidence/ready-p0i-hibernation-benchmark.json
python3 scripts/bench_scroll_same_viewport.py --control /tmp/zen-control-549b/zen-rust-linux-x86_64/zen --sizes 1,5,20,50 --runs 3 --output docs/evidence/ready-p0i-same-viewport-scroll.json
```

The scroll control path is the locally extracted, checksum-verified `v0.2.0-experimental` binary; it is not committed because the binary is large. The raw JSON records both binary SHA-256 values.

## Final-milestone Linux baseline (hibernation off by default)

Measured on the same VM (`Linux 6.8.x x86_64`, Xvfb 1280x900) with the final HEAD release binary, loopback fixture, 3 runs per row; hibernation is off by default (`hibernate_inactive_tabs: false`), so all tab processes stay live and no memory is hidden behind sleeping tabs.

- Cold visible window: median 177.2 ms (runs 371.6, 177.2, 128.5); warm visible window median 168.4 ms; cold render beacon median 382.9 ms (runs 653.3, 382.9, 282.5). First-run outliers reflect cold cache/process warmup and are reported, not trimmed.

| Live tabs | RSS median (MiB) | PSS median (MiB) | Processes | FDs | Idle CPU median |
|---:|---:|---:|---:|---:|---:|
| 1 | 439.4 (runs 439.4, 438.9, 444.2) | 392.4 | 2 | 162 | 0.33% |
| 5 | 1065.0 (runs 1071.3, 1065.0, 1062.6) | 636.2 | 6 | 414 | 0.33% |
| 20 | 3422.7 (runs 3425.3, 3419.9, 3422.7) | 1530.8 | 21 | 1360 | 0.65% |
| 50 | 8133.7 (runs 8132.4, 8133.7, 8133.7) | 3317.4 | 51 | 3251 | 0.64% |

Memory scales roughly linearly at ~160 MiB RSS per live tab because every tab is a live Servo process; this is the honest cost of hibernation-off, not a regression.

Scroll CPU (40 real X11 wheel events over the same controlled viewport, process-tree CPU time, percent of one core), current build vs `ab2c716` control re-measured same day:

| Live tabs | Current p50 / p95 | Control p50 / p95 |
|---:|---:|---:|
| 1 | 47.7% / 52.4% | 50.0% / 52.4% |
| 5 | 50.6% / 59.2% | 49.0% / 49.1% |
| 20 | 48.7% / 52.1% | 48.6% / 53.3% |
| 50 | 45.7% / 47.6% | 47.7% / 48.6% |

The 5-tab p95 outlier (59.2%) comes from one noisy run; medians across all sizes match control within noise. Raw data: `docs/evidence/benchmark-results-final.json`, `docs/evidence/bench-scroll-final.json`, `docs/evidence/bench-scroll-final-2050.json`. Note: the scroll harness originally assumed hibernation pruned background content processes; with hibernation off by default it now expects all tab processes live (`ZEN_SCROLL_EXPECT_ALL_LIVE`).

## Lifecycle-milestone A/B hibernation benchmark (same VM, Xvfb 1280x900, loopback fixture, 3 runs/row)

Measured with the lifecycle HEAD release binary, `--benchmark-tabs` synthetic fixture tabs, hibernation opt-in (`ZEN_HIBERNATE_INACTIVE=1`, cap 8 live background tabs) versus genuinely-live control (`ZEN_MAX_LIVE_BACKGROUND_TABS=1000`). All hibernated cases converged to the expected live-process count in every run (0 mismatches), which is also the end-to-end proof that automatic hibernation still completes with the unified eligibility predicate and in-page safety probe. These are controlled same-fixture measurements, not universal memory promises for real web pages.

| Tabs | Mode | RSS p50 (MiB) | PSS p50 (MiB) | Processes p50 | FDs p50 | Idle CPU p50 | Restore latency p50 |
|---:|---|---:|---:|---:|---:|---:|---:|
| 1 | opt-in | 453 | 407 | 2 | 157 | 0.33% | — |
| 5 | opt-in | 1099 | 657 | 6 | 389 | 0.33% | — |
| 20 | opt-in | 1815 | 974 | 10 | 624 | 0.65% | 86 ms |
| 50 | opt-in | 2024 | 1182 | 10 | 641 | 0.66% | 80 ms |
| 50 | live-control | 8320 | 3368 | 51 | 3000 | 0.0% | — |
| 100 | opt-in | 2370 | 1528 | 10 | 671 | 0.65% | 107 ms |

At 50 tabs the opt-in policy holds RSS at 24% of the genuinely-live control (2024 vs 8320 MiB) and PSS at 35% (1182 vs 3368 MiB); lazy restore of a sleeping tab completes in ~80–110 ms. Memory above the process floor still grows slowly with tab count because session/state bookkeeping is per-tab. Raw data: `docs/evidence/lifecycle-ab-benchmark.json`.
