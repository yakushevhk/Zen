# Benchmarks

## Closure measurement: `ZEN-PARITY-CLOSURE-2304`

Measured on the same VM: Ubuntu 22.04.5, Linux 6.8.0-1060-aws, x86_64, 8 logical CPUs, X11/Xvfb, controlled `fixtures/browser-test.html` over loopback HTTP. Baseline was the preserved initial-main release binary (`2462c92fdd1cb721921dd508471fe9b27a42aa69`, sha256 `b1dc265165d1bb7b822d8f0f31d4582dd831d3a17fed0da0062bcf17fc695dcb`); candidate sha256 was `add4841686d2cc05c0a19144a4b8ce51fa1045c4d934613a2a0bfcbd996f6a22`; upstream was Zen Browser stable 1.28b/Firefox 162.0.2. Upstream was run in a network namespace with only loopback available.

**Important limitation:** each row is one run, not a statistically robust benchmark. Differences near measurement noise must not be generalized. The upstream browser uses a different process/cache/tab-pooling model, so process counts and memory are not implementation-normalized. These rows answer only what was externally observed for this fixture on this VM. The checked-in harness was corrected after the run so an upstream symlinked install reports the resolved installation size; the actual upstream install tree was about 416 MiB.

Raw data: `evidence/closure-2304/benchmark-baseline-r1.json`, `benchmark-candidate-final.json`, `benchmark-upstream-r1.json`, `interaction-baseline-r1.json`, `interaction-candidate-final.json`, `interaction-upstream-r1.json`, and `hibernation-benchmark-final.json`.

### Startup and first render beacon

“Startup” is externally observed time to a visible window. “First render beacon” is the controlled page's double-`requestAnimationFrame` loopback beacon, not standards-compliant browser-internal FCP.

| Browser | Cold startup ms | Warm startup ms | Cold render beacon ms | Warm render beacon ms |
|---|---:|---:|---:|---:|
| Baseline Rust | 243.0 | 195.0 | 797.5 | 817.2 |
| Candidate Rust | 137.3 | 133.9 | 348.8 | 247.1 |
| Upstream Zen 1.28b | 1088.2 | 805.7 | 1643.0 | 1539.3 |

![Startup graph](evidence/closure-2304/benchmark-startup.svg)

### Live-tab memory, CPU and process count

RSS/PSS sum the whole child process tree. CPU values are percent of one logical core. Scroll CPU is measured during synthetic real-wheel scrolling, not a latency measurement.

| Browser | Tabs | RSS MiB | PSS MiB | Processes | Idle CPU % | Startup/load CPU % | Scroll CPU % |
|---|---:|---:|---:|---:|---:|---:|---:|
| Baseline | 1 | 455.7 | 338.8 | 2 | 0.33 | 46.12 | 48.53 |
| Candidate | 1 | 445.0 | 267.2 | 2 | 0.66 | 14.74 | 37.98 |
| Upstream | 1 | 1561.5 | 623.4 | 13 | 32.83 | 112.15 | 41.04 |
| Baseline | 5 | 1082.4 | 594.8 | 6 | 0.00 | 60.72 | 57.50 |
| Candidate | 5 | 1064.4 | 530.4 | 6 | 0.66 | 28.29 | 40.50 |
| Upstream | 5 | 2481.6 | 936.6 | 20 | 38.49 | 170.80 | 41.74 |
| Baseline | 20 | 3439.4 | 1503.9 | 21 | 0.33 | 131.38 | 50.54 |
| Candidate | 20 | 3436.7 | 1459.0 | 21 | 0.33 | 109.98 | 55.44 |
| Upstream | 20 | 3683.4 | 1946.3 | 22 | 294.08 | 172.23 | 40.02 |
| Baseline | 50 | 8139.5 | 3290.8 | 51 | 15.38 | 242.41 | 52.25 |
| Candidate | 50 | 8164.7 | 3267.8 | 51 | 1.28 | 237.55 | 41.70 |
| Upstream | 50 | 2162.2 | 1370.8 | 11 | 146.55 | 159.17 | 188.67 |

![Memory graph](evidence/closure-2304/benchmark-memory-rss.svg)

Observations limited to this fixture/run: candidate and baseline are effectively unchanged; the small startup difference is within single-run noise. The Rust candidate used less memory than upstream at 1/5/20 mostly-idle controlled tabs, while upstream's 50-tab row had fewer resident processes because of Firefox process pooling/unloading behavior. Upstream consumed more CPU during load/idle settling in these rows. No universal performance winner is claimed.

### Reload interaction latency

`scripts/bench_interaction.py` measures externally timed Ctrl+R keypress to the controlled page's next double-`requestAnimationFrame` beacon. It includes key delivery, reload and rendering; it is not merely input dispatch and not a web-vitals metric.

| Browser | 1 tab ms | 5 tabs ms | 20 tabs ms | 50 tabs ms |
|---|---:|---:|---:|---:|
| Baseline Rust | 44.5 | 55.4 | 47.0 | 55.1 |
| Candidate Rust | 46.4 | 70.3 | 65.2 | 48.9 |
| Upstream Zen | 43.6 | 44.8 | 108.3 | 6603.2 |

The upstream 50-tab value is a real measurement but likely reflects contention/process pooling in this single run; it must not be generalized without repeats.

### Hibernation and wake

`scripts/bench_hibernation.py` used the candidate release binary on Xvfb 1280x900, one run per row, explicit opt-in hibernation with at most eight non-visible live background tabs. Restore latency is click-to-`LoadStatus::Complete` on the loopback fixture, not click-to-first-paint.

| Size/mode | Settle seconds | RSS MiB | PSS MiB | Processes | Idle CPU % | Restore latency ms |
|---|---:|---:|---:|---:|---:|---:|
| 1 hibernation opt-in | 3.556 | 454.9 | 278.2 | 2 | 0.33 | — |
| 5 hibernation opt-in | 3.561 | 1104.7 | 556.7 | 6 | 0.00 | — |
| 20 hibernation opt-in | 4.938 | 1824.5 | 884.2 | 10 | 0.33 | 72 |
| 50 hibernation opt-in | 7.878 | 2014.3 | 1074.9 | 10 | 0.33 | 87 |
| 50 genuinely live control | 4.106 | 8357.8 | 3306.2 | 51 | 0.00 | — |

At 50 controlled fixture tabs, opt-in hibernation reduced measured RSS by about 75.9% and PSS by about 67.5% versus the genuinely live control. This is not free memory or full session-state suspension: initial creation still peaks while tabs are opened, suspended pages are reloaded, and unsaved page state cannot be honestly preserved by this mechanism.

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
