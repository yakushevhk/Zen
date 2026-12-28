# Benchmarks

## Final repeated measurement: `OWNER-FULL-MAIN-1228-0038-ZEN`

Measured on 2026-12-27/28 UTC on the same VM inside a user+network namespace with only loopback, three independent runs per row, Xvfb and the owned `browser-test.html` fixture. Candidate release binary sha256 `3a47978d9d0bcf7e48b07d71a277ff5f5bdf8197e8b966dab42be7c8b6af270a`; upstream is Zen stable 1.28b (`BuildID=20261222114315`). Raw per-run arrays and exact method text: `evidence/final-ux-1228/final-benchmark-1228.json` (sha256 `3e136e42631e2b0837a7894ab677fbaecfe76cda0396c7c2aa9721910395f979`). Zero benchmark runs failed. Values below are median/p95/variance; p95 is nearest-rank over only three runs, so it is essentially the maximum and not a robust tail statistic. No performance winner is claimed.

Startup/render values are milliseconds. Warm startup is same-profile reuse, not a browser-internal warm-cache guarantee.

| Metric | Candidate median/p95/variance | Upstream median/p95/variance |
|---|---:|---:|
| Cold startup | 193.0/195.3/65.26 | 1237.3/2916.0/981908.44 |
| Warm startup | 253.3/321.9/5050.1 | 1228.8/1780.2/118851.24 |
| Cold render beacon | 740.2/744.8/348.76 | 1907.2/4394.4/2073978.43 |
| Warm render beacon | 794.0/1085.9/36731.24 | 2180.2/3164.8/374449.37 |

Memory is MiB process-tree RSS/PSS; CPU is percent of one logical core. Processes/FDs are counts. Scroll CPU is synthetic wheel-input CPU, not frame latency.

| Tabs | Metric | Candidate median/p95/variance | Upstream median/p95/variance |
|---:|---|---:|---:|
| 1 | peak RSS | 490.6/490.6/6.75 | 1610.8/1613.0/3.46 |
| 1 | peak PSS | 413.0/413.8/7.21 | 716.0/716.1/1.02 |
| 1 | settled RSS | 460.6/460.8/0.02 | 1594.7/1608.0/90.24 |
| 1 | settled PSS | 383.4/383.9/0.25 | 694.4/711.7/136.93 |
| 1 | idle CPU % | 0.33/0.33/0.0 | 42.04/47.59/31.25 |
| 1 | startup/load CPU % | 33.35/44.09/67.36 | 79.41/114.44/446.52 |
| 1 | scroll CPU % | 54.54/64.52/39.73 | 56.13/63.87/28.84 |
| 1 | processes | 2/2/0 | 13/13/0 |
| 1 | FDs | 162/162/0 | 522/522/0 |
| 10 | peak RSS | 1902.6/1904.9/23.46 | 3072.3/3075.0/9.34 |
| 10 | peak PSS | 959.1/959.3/50.44 | 1396.3/1398.4/19.6 |
| 10 | settled RSS | 1881.9/1882.3/18.79 | 3045.3/3046.8/22.7 |
| 10 | settled PSS | 933.8/936.3/6.76 | 1358.9/1362.0/13.04 |
| 10 | idle CPU % | 0.33/0.33/0.0 | 37.61/40.85/6.9 |
| 10 | startup/load CPU % | 54.74/80.03/510.36 | 119.03/128.23/34.26 |
| 10 | scroll CPU % | 58.58/61.19/22.9 | 53.37/57.0/6.09 |
| 10 | processes | 11/11/0 | 22/22/0 |
| 10 | FDs | 730/730/0.33 | 895/896/0.33 |
| 50 | peak RSS | 8201.9/8203.0/38.11 | 5775.7/5776.4/4.32 |
| 50 | peak PSS | 3350.3/3356.9/26.76 | 4033.2/4065.2/400.21 |
| 50 | settled RSS | 8166.0/8168.7/10.32 | 5675.0/5692.3/282.32 |
| 50 | settled PSS | 3316.2/3323.7/24.33 | 3942.4/3949.5/394.54 |
| 50 | idle CPU % | 0.96/1.58/0.23 | 50.92/155.4/3710.76 |
| 50 | startup/load CPU % | 77.37/87.99/47.4 | 166.42/183.99/141.63 |
| 50 | scroll CPU % | 53.47/54.15/0.36 | 53.53/74.09/156.03 |
| 50 | processes | 51/51/0 | 22/22/0 |
| 50 | FDs | 3254/3254/0.33 | 896/896/0.33 |

Interpretation is deliberately narrow: the candidate uses one content process per live controlled tab in default mode (2/11/51 processes at 1/10/50 tabs), while upstream Firefox/Zen pools/unloads processes (13/22/22). The candidate's 50-tab peak RSS was higher in this exact run set while upstream retained much higher idle CPU after the bounded settle; these are different memory/scheduler tradeoffs, not a winner. The candidate's default 50-tab scale is realistic but memory-heavy on this 32 GiB VM; opt-in hibernation remains a separate state-lossy feature documented below. Upstream direct command-line launching and process pooling are not implementation-normalized with the candidate.


## Per-process 50-tab profile: `OWNER-LOCAL-VALIDATION-1228-0334`

Measured on 2026-12-28 on the same VM inside a user+network namespace with only loopback, exact release binary sha256 `9f3485fc0e7369f2f8fceb9e83e4591afb1225e9730e27520cda1746feea00ad`, 50 owned `browser-test.html` fixture tabs, sampled with psutil `memory_full_info` after a 25 s settle. Raw JSON: `evidence/process-profile-1228/process-profile-50tab.json` (committed copy). One profiling pass, not a repeated median — the repeated medians above remain the comparative evidence.

| Role | Processes | RSS MiB total | PSS MiB total | Threads | Max per-process RSS MiB |
|---|---:|---:|---:|---:|---:|
| main | 1 | 1504.9 | 1438.7 | 1207 | 1504.9 |
| content | 50 | 6661.8 | 1876.6 | 1900 | 133.9 |
| **total** | 51 | 8166.7 | 3315.3 | 3107 | — |

Per-content-process RSS is uniform (mean/median/max 133.2/133.2/133.9 MiB, 38 threads each): memory scales linearly with live tab count, and no single content process dominates. The main process concentrates shared UI/engine memory (1.5 GiB RSS) and threads (1207); this is the Servo/GPUI process architecture, consistent with the baseline measurements above, not a leak regression — the 12/12 lifecycle matrix still passes with zero orphaned processes. An upstream profile pass was attempted in the same harness but upstream did not launch its full tab set inside the namespace in this quick single-shot configuration (single process, 204.5 MiB — invalid sample, discarded); the repeated upstream comparison above remains the valid same-machine upstream evidence. No memory winner is claimed.

## Owner-audit repeated measurement: `OWNER-FULL-AUDIT-ZEN-1227-1751`

Measured after the owner-audit corrections on the same VM and loopback fixture server with three independent runs per row. Candidate release binary sha256 `ba490950f4abe010cfdcee9df981732c65b4964a704ab5b9ee76146a01f71a6e`; baseline remains the preserved initial-main release binary `2462c92fdd1cb721921dd508471fe9b27a42aa69`. Raw aggregate data with per-run arrays: `evidence/visual-reset-1227/benchmark-baseline-3run.json` and `benchmark-candidate-3run.json`.

Method corrections in `scripts/benchmark.py`: failed runs are excluded from aggregates but separately reported; p95 is nearest-rank for these small samples; startup memory/CPU rows use a bounded sustained-quiet settle because a visible window is not load completion at 50 tabs. Browser cleanup targets the launched process group so interrupted multiprocess children cannot contaminate later runs. There were zero failed runs in either final file. Scroll CPU is percent of one logical core during synthetic wheel input and is highly variable; it is not a frame-time measurement. No winner is claimed.

Startup table values are median/p95/variance milliseconds.

| Metric | Baseline median/p95/variance | Candidate median/p95/variance |
|---|---:|---:|
| Cold startup | 152.8/165.7/278.3 | 140.7/145.3/123.1 |
| Warm startup | 172.2/176.5/418.8 | 140.6/146.8/16.7 |
| Cold render beacon | 298.9/356.9/1577.3 | 416.9/425.6/6792.4 |
| Warm render beacon | 389.9/407.2/1099.7 | 343.2/400.1/2035.5 |

Memory/CPU table values are median/p95/variance MiB or percent of one logical core; all nine runs per row succeeded.

| Tabs | Metric | Baseline median/p95/variance | Candidate median/p95/variance |
|---:|---|---:|---:|
| 1 | peak RSS MiB | 472.0/475.9/24.9 | 468.4/469.5/14.6 |
| 1 | peak PSS MiB | 387.0/391.4/26.2 | 383.8/384.8/13.1 |
| 1 | settled RSS MiB | 440.7/443.4/3.0 | 446.3/449.5/13.4 |
| 1 | settled PSS MiB | 355.9/358.4/2.2 | 361.6/364.9/11.9 |
| 1 | idle CPU % | 0.33/0.33/0.04 | 0.33/0.66/0.04 |
| 1 | scroll CPU % | 49.52/50.82/1.00 | 57.75/59.08/2.83 |
| 10 | peak RSS MiB | 1874.6/1891.1/94.8 | 1880.3/1889.5/45.2 |
| 10 | peak PSS MiB | 927.7/940.4/61.9 | 927.5/939.3/48.0 |
| 10 | settled RSS MiB | 1849.3/1859.5/52.4 | 1855.2/1862.4/23.8 |
| 10 | settled PSS MiB | 902.4/909.0/32.2 | 904.3/912.2/28.2 |
| 10 | idle CPU % | 0.33/0.33/0.00 | 0.98/0.98/0.04 |
| 10 | scroll CPU % | 50.79/51.74/1.69 | 56.15/61.50/11.39 |
| 50 | peak RSS MiB | 8158.4/8161.3/25.9 | 8171.8/8180.6/31.8 |
| 50 | peak PSS MiB | 3323.7/3324.2/17.1 | 3327.6/3331.6/9.9 |
| 50 | settled RSS MiB | 8122.4/8123.0/2.2 | 8137.1/8140.2/5.5 |
| 50 | settled PSS MiB | 3285.6/3288.4/2.8 | 3291.5/3292.5/0.4 |
| 50 | idle CPU % | 0.64/0.96/0.10 | 0.63/0.96/0.10 |
| 50 | scroll CPU % | 45.38/49.48/6.93 | 54.56/56.96/7.24 |

Process shape at the same settled measurement point:

| Tabs | Baseline processes | Candidate processes | Baseline FDs | Candidate FDs |
|---:|---:|---:|---:|---:|
| 1 | 2 | 2 | 162 | 162 |
| 10 | 11 | 11 | 729 | 730 |
| 50 | 51 | 51 | 3252 | 3250 |

The 50-tab median peak differences are `+13.4` MiB RSS and `+3.9` MiB PSS for the candidate. The original visual-reset observation was `+59.1/+24.6` MiB; after removing the extra page-realm script and caching redundant visibility notifications, peak PSS is close while RSS remains only slightly higher. Given cross-run variance, shared-memory attribution and identical process/FD shape, the honest conclusion is **no meaningful retained-surface/process-count regression detected**. Candidate idle/scroll CPU is not better and must not be presented as a win; scroll CPU in particular is noisy and was higher in this exact candidate run set.

Earlier process-lifecycle evidence files: `evidence/visual-reset-1227/process-lifecycle-50tabs.json` and `process-watch-candidate-50tabs.json`. At 50 live controlled tabs both binaries keep one main browser process plus 50 content processes. Hidden webviews are throttled/resized by the UI, but they are not discarded in this default benchmark mode; opt-in hibernation remains a separate feature because it reloads pages and cannot preserve unsaved state. The earlier candidate/baseline lifecycle defect was externally visible: SIGTERM could leave content children running. The candidate has since been corrected and the 12-case controlled lifecycle matrix in `docs/evidence/lifecycle-1228-0035/` passes; benchmark scripts still clean their own launched process group only as test harness cleanup, never as a product behavior claim.

## Historical closure measurement: `ZEN-PARITY-CLOSURE-2304`

Measured on the same VM: Ubuntu 22.04.5, Linux 6.8.0-1060-aws, x86_64, 8 logical CPUs, X11/Xvfb, controlled `fixtures/browser-test.html` over loopback HTTP. Baseline was the preserved initial-main release binary (`2462c92fdd1cb721921dd508471fe9b27a42aa69`, sha256 `b1dc265165d1bb7b822d8f0f31d4582dd831d3a17fed0da0062bcf17fc695dcb`); candidate sha256 was `add4841686d2cc05c0a19144a4b8ce51fa1045c4d934613a2a0bfcbd996f6a22`; upstream was Zen Browser stable 1.28b/Firefox 162.0.2. Upstream was run in a network namespace with only loopback available.

**Important limitation:** each row is one run, not a statistically robust benchmark. Differences near measurement noise must not be generalized. The upstream browser uses a different process/cache/tab-pooling model, so process counts and memory are not implementation-normalized. These rows answer only what was externally observed for this fixture on this VM. RSS/PSS are process-tree sums. “Settled” is the maximum of two post-load samples; “peak” is the maximum seen by a 50 ms sampler during the benchmark run, so it is a sampled peak rather than a theoretically perfect instantaneous high-water mark.

Raw data: `evidence/closure-2304/benchmark-baseline-final.json`, `benchmark-candidate-final.json`, `benchmark-upstream-final.json`, `interaction-baseline-r1.json`, `interaction-candidate-final.json`, `interaction-upstream-r1.json`, and `hibernation-benchmark-final.json`.

### Startup and first render beacon

“Startup” is externally observed time to a visible window. “First render beacon” is the controlled page's double-`requestAnimationFrame` loopback beacon, not standards-compliant browser-internal FCP.

| Browser | Cold startup ms | Warm startup ms | Cold render beacon ms | Warm render beacon ms |
|---|---:|---:|---:|---:|
| Baseline Rust | 370.0 | 206.1 | 1254.3 | 869.8 |
| Candidate Rust | 207.2 | 216.1 | 727.1 | 897.3 |
| Upstream Zen 1.28b | 1132.0 | 761.4 | 1649.6 | 1438.3 |

![Startup graph](evidence/closure-2304/benchmark-startup.svg)

### Live-tab memory, CPU and process count

CPU values are percent of one logical core. Scroll CPU is measured during synthetic real-wheel scrolling, not a latency measurement.

| Browser | Tabs | Peak RSS MiB | Peak PSS MiB | Settled RSS MiB | Settled PSS MiB | Processes | Idle CPU % | Startup/load CPU % | Scroll CPU % |
|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| Baseline | 1 | 495.1 | 382.0 | 452.7 | 339.6 | 2 | 0.33 | 44.97 | 59.83 |
| Baseline | 5 | 1106.5 | 619.8 | 1087.3 | 600.5 | 6 | 0.66 | 61.72 | 46.56 |
| Baseline | 20 | 3470.0 | 1537.0 | 3434.8 | 1501.7 | 21 | 0.33 | 133.46 | 45.50 |
| Baseline | 50 | 8186.8 | 3333.8 | 8153.4 | 3300.9 | 51 | 5.71 | 249.98 | 52.89 |
| Candidate | 1 | 490.5 | 377.9 | 450.4 | 337.8 | 2 | 0.33 | 48.52 | 50.84 |
| Candidate | 5 | 1112.8 | 624.7 | 1086.7 | 598.7 | 6 | 0.00 | 67.41 | 47.50 |
| Candidate | 20 | 3492.7 | 1542.6 | 3462.5 | 1512.4 | 21 | 0.33 | 132.49 | 46.68 |
| Candidate | 50 | 8218.4 | 3335.5 | 8197.5 | 3315.0 | 51 | 0.96 | 270.97 | 55.10 |
| Upstream | 1 | 1559.3 | 672.6 | 1556.7 | 666.8 | 13 | 31.65 | 103.53 | 31.95 |
| Upstream | 5 | 2500.4 | 997.6 | 2480.8 | 976.6 | 20 | 37.27 | 156.41 | 34.03 |
| Upstream | 20 | 3694.9 | 1986.1 | 3686.7 | 1977.8 | 22 | 229.26 | 170.85 | 39.18 |
| Upstream | 50 | 4213.2 | 2863.9 | 2406.2 | 1659.7 | 11 | 140.25 | 152.07 | 206.37 |

![Memory graph](evidence/closure-2304/benchmark-memory-rss.svg)

Observations limited to this fixture/run: candidate and baseline memory/process shape remain close; the startup differences are single-run observations and must not be generalized. The Rust candidate used less memory than upstream at 1/5/20 mostly-idle controlled tabs, while upstream's 50-tab settled row had fewer resident processes because of Firefox process pooling/unloading behavior. Upstream consumed more CPU during load/idle settling in these rows. No universal performance winner is claimed.

### Reload interaction latency

`scripts/bench_interaction.py` measures externally timed Ctrl+R keypress to the controlled page's next double-`requestAnimationFrame` beacon. It includes key delivery, reload and rendering; it is not merely input dispatch and not a web-vitals metric. These rows were not affected by the peak-memory sampler change.

| Browser | 1 tab ms | 5 tabs ms | 20 tabs ms | 50 tabs ms |
|---|---:|---:|---:|---:|
| Baseline Rust | 44.5 | 55.4 | 47.0 | 55.1 |
| Candidate Rust | 46.4 | 70.3 | 65.2 | 48.9 |
| Upstream Zen | 43.6 | 44.8 | 108.3 | 6603.2 |

The upstream 50-tab value is a real measurement but likely reflects contention/process pooling in this single run; it must not be generalized without repeats.

### Hibernation and wake

`scripts/bench_hibernation.py` used the exact candidate release binary on Xvfb 1280x900, one run per row, explicit opt-in hibernation with at most eight non-visible live background tabs. Restore latency is click-to-`LoadStatus::Complete` on the loopback fixture, not click-to-first-paint. Settled memory is the post-settle snapshot; peak memory is sampled at 100 ms during startup, measurement and wake.

| Size/mode | Settle seconds | Settled RSS MiB | Settled PSS MiB | Peak RSS MiB | Peak PSS MiB | Processes | Idle CPU % | Restore latency ms |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 hibernation opt-in | 3.052 | 454.8 | 340.3 | 454.8 | 340.3 | 2 | 0.00 | — |
| 5 hibernation opt-in | 3.054 | 1094.3 | 593.0 | 1094.3 | 593.0 | 6 | 0.33 | — |
| 20 hibernation opt-in | 4.443 | 1792.4 | 889.1 | 2320.9 | 1041.5 | 10 | 0.00 | 71 |
| 50 hibernation opt-in | 9.449 | 2027.8 | 1126.2 | 5632.5 | 2344.0 | 10 | 0.33 | 59 |
| 50 genuinely live control | 4.136 | 8366.5 | 3337.4 | 8366.5 | 3337.4 | 51 | 0.32 | — |

At 50 controlled fixture tabs, opt-in hibernation reduced settled measured RSS by about 75.8% and PSS by about 66.3% versus the genuinely live control. Sampled peak reduction was smaller (32.7% RSS, 29.8% PSS) because all tabs must initially be created before inactive tabs can suspend. This is not free memory or full session-state suspension: suspended pages are reloaded, and unsaved page state cannot be honestly preserved by this mechanism.

## Reproduce

```sh
cargo build --release -p zen-browser
ZEN_RUST_BIN=/home/ubuntu/zen-baseline-release-2462c92 python3 scripts/benchmark.py --runs 1 --kinds rust --output /tmp/benchmark-baseline.json
python3 scripts/benchmark.py --runs 1 --kinds rust --output /tmp/benchmark-candidate.json
python3 scripts/benchmark.py --runs 1 --kinds upstream --output /tmp/benchmark-upstream.json
python3 scripts/bench_interaction.py --kinds rust,upstream --output /tmp/interaction.json
python3 scripts/bench_hibernation.py --sizes 1,5,20,50 --runs 1 --output /tmp/hibernation.json
```

For safety and comparability the closure runs were executed inside `unshare -Urn` with loopback enabled. A display is required. `--benchmark-tabs` is a controlled-test launch mode, not a normal user feature.

## Historical measurements

Longer historical benchmark notes remain below in repository history and older evidence files. They were useful during development but are not fresh proof for this closure candidate.
