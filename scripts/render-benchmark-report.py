#!/usr/bin/env python3
"""Render benchmark JSON into graphs and docs/BENCHMARKS.md."""

import argparse
import json
import statistics
from pathlib import Path

import matplotlib.pyplot as plt

ROOT = Path(__file__).resolve().parents[1]


def series(summary, kind, key):
    return [(row["tabs"], row["rss_mib"]["median"], row["idle_cpu_percent"]["median"]) for row in summary[kind]["memory"]]


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("results")
    parser.add_argument("engine_results")
    parser.add_argument("--output-dir", default=str(ROOT / "docs" / "evidence"))
    args = parser.parse_args()
    outdir = Path(args.output_dir)
    outdir.mkdir(parents=True, exist_ok=True)
    data = json.loads(Path(args.results).read_text())
    engine = json.loads(Path(args.engine_results).read_text())
    summary = data["summary"]

    fig, axes = plt.subplots(1, 3, figsize=(15, 4.5))
    for kind, label, color in [("rust", "Zen Rust/Servo", "#7c6cf2"), ("upstream", "Zen/Firefox", "#e67e22")]:
        rows = series(summary, kind, "memory")
        tabs = [row[0] for row in rows]
        rss = [row[1] for row in rows]
        cpu = [row[2] for row in rows]
        axes[0].plot(tabs, rss, marker="o", label=label, color=color)
        axes[2].plot(tabs, cpu, marker="o", label=label, color=color)
    axes[0].set_title("Resident memory by tab count")
    axes[0].set_xlabel("live controlled tabs")
    axes[0].set_ylabel("process-tree RSS MiB")
    axes[0].set_xscale("log")
    axes[0].set_xticks([1, 5, 20, 50], [1, 5, 20, 50])
    axes[0].grid(True, alpha=0.25)

    labels = ["cold window", "warm window", "cold render beacon", "warm render beacon"]
    keys = ["cold_startup_ms", "warm_startup_ms", "cold_first_render_beacon_ms", "warm_first_render_beacon_ms"]
    x = range(len(labels))
    width = 0.35
    for offset, kind, label, color in [(-width/2, "rust", "Zen Rust/Servo", "#7c6cf2"), (width/2, "upstream", "Zen/Firefox", "#e67e22")]:
        vals = [summary[kind].get(key, {}).get("median") or 0 for key in keys]
        axes[1].bar([pos + offset for pos in x], vals, width=width, label=label, color=color)
    axes[1].set_title("Startup and controlled render beacon")
    axes[1].set_ylabel("ms (lower is better)")
    axes[1].set_xticks(list(x), labels, rotation=20, ha="right")
    axes[1].grid(True, axis="y", alpha=0.25)

    axes[2].set_title("Idle CPU after settle")
    axes[2].set_xlabel("live controlled tabs")
    axes[2].set_ylabel("% of one CPU core")
    axes[2].set_xscale("log")
    axes[2].set_xticks([1, 5, 20, 50], [1, 5, 20, 50])
    axes[2].grid(True, alpha=0.25)
    for ax in axes:
        ax.legend()
    fig.tight_layout()
    graph = outdir / "benchmark-comparison.png"
    fig.savefig(graph, dpi=150)

    rows = engine["rows"]
    intervals = [v for row in rows for v in row.get("frame_intervals_ms", [])]
    engine_stats = {}
    for key in ["create_tab_ms", "first_compositor_frame_ms", "load_complete_ms", "synthetic_input_to_observable_dom_ms", "preloaded_tab_switch_to_frame_ms", "frames_in_1200ms"]:
        values = [row[key] for row in rows if row.get(key) is not None]
        if values:
            engine_stats[key] = {"median": statistics.median(values), "min": min(values), "max": max(values)}
    frame_stats = None
    if intervals:
        frame_stats = {"median": statistics.median(intervals), "min": min(intervals), "max": max(intervals), "count": len(intervals)}

    def fmt_metric(metric):
        if not metric:
            return "not measured"
        return f"{metric['median']:.2f} ms (range {metric['min']:.2f}–{metric['max']:.2f})"

    def fmt_plain(metric, unit):
        if not metric or metric.get("median") is None:
            return "not measured"
        return f"{metric['median']:.1f} {unit} (range {metric['min']:.1f}–{metric['max']:.1f}; runs {', '.join(str(v) for v in metric['runs'])})"

    artifact = ROOT / "target" / "artifacts" / "zen-rust-linux-x86_64.tar.xz"
    artifact_note = (
        f" The packaged Linux tar.xz was {artifact.stat().st_size / 1024 / 1024:.1f} MiB."
        if artifact.exists()
        else ""
    )
    lines = [
        "# Benchmarks",
        "",
        "## Method and machine",
        "",
        f"- Machine: `{data['machine']['platform']} {data['machine']['release']}`, `{data['machine']['machine']}`, {data['machine']['cpus']} visible CPU cores; VM memory was 32 GiB.",
        "- Browser versions: this repository release build versus upstream Zen `1.28b` Linux x86_64 (`zen.linux-x86_64.tar.xz`).",
        "- Page: `fixtures/browser-test.html` over loopback HTTP, same server/page for both browsers.",
        "- Repetitions: 3 cold+warm process launches and 3 launches at each tab count; tables report median with range.",
        "- `startup` means first externally visible OS window, not content paint. `render beacon` is the controlled page's double-`requestAnimationFrame` loopback callback, an approximation of first rendered content rather than spec-compliant FCP.",
        "- RSS is the sum of the root browser process and every child process. It is not PSS, so shared pages can be counted multiple times; this is intentional because the requested metric was RSS.",
        "- Idle CPU is a 3-second `/proc` CPU-time delta after a 4-second settle. Startup/load CPU is process-tree CPU time from launch to that settle point. Scroll CPU is measured while sending 40 real X11 wheel clicks to the visible window. 100% means one full CPU core, so values may exceed 100%.",
        "- Energy could not be measured: this VM exposes no `/sys/class/powercap` RAPL or battery interface.",
        f"- Disk size: Zen Rust release binary {(ROOT / 'target/release/zen').stat().st_size / 1024 / 1024:.1f} MiB; upstream Zen extracted installation was about 416 MiB on the same VM (its small launcher binary alone is not comparable).{artifact_note}",
        "- Internal frame timestamps are recorded after embedder readback/present; they include the cost of this project's non-zero-copy embedding path. Synthetic input latency includes the JavaScript-evaluation round trip used to observe the DOM change.",
        "",
        "## Summary graph",
        "",
        "![benchmark comparison](evidence/benchmark-comparison.png)",
        "",
        "## External comparison",
        "",
        "| Metric | Zen Rust/Servo | Upstream Zen/Firefox |",
        "|---|---:|---:|",
    ]
    for label, key, unit in [
        ("Cold visible window", "cold_startup_ms", "ms"),
        ("Warm visible window", "warm_startup_ms", "ms"),
        ("Cold render beacon", "cold_first_render_beacon_ms", "ms"),
        ("Warm render beacon", "warm_first_render_beacon_ms", "ms"),
    ]:
        lines.append(f"| {label} | {fmt_plain(summary['rust'].get(key), unit)} | {fmt_plain(summary['upstream'].get(key), unit)} |")
    lines += ["", "| Live tabs | Rust RSS / processes | Upstream RSS / processes | Rust idle/load/scroll CPU | Upstream idle/load/scroll CPU |", "|---:|---:|---:|---:|---:|"]
    for index, row in enumerate(summary["rust"]["memory"]):
        other = summary["upstream"]["memory"][index]
        lines.append(
            f"| {row['tabs']} | {fmt_plain(row['rss_mib'], 'MiB')} / {fmt_plain(row.get('process_count', {'median': None}), 'procs')} | {fmt_plain(other['rss_mib'], 'MiB')} / {fmt_plain(other.get('process_count', {'median': None}), 'procs')} | {fmt_plain(row['idle_cpu_percent'], '%')} / {fmt_plain(row.get('startup_load_cpu_percent', {'median': None}), '%')} / {fmt_plain(row.get('scroll_cpu_percent', {'median': None}), '%')} | {fmt_plain(other['idle_cpu_percent'], '%')} / {fmt_plain(other.get('startup_load_cpu_percent', {'median': None}), '%')} / {fmt_plain(other.get('scroll_cpu_percent', {'median': None}), '%')} |"
        )
    lines += [
        "",
        "## Engine-level Zen Rust measurements",
        "",
        "| Metric | Median/range |",
        "|---|---:|",
        f"| Engine tab creation | {fmt_metric(engine_stats.get('create_tab_ms'))} |",
        f"| First compositor frame | {fmt_metric(engine_stats.get('first_compositor_frame_ms'))} |",
        f"| Load complete | {fmt_metric(engine_stats.get('load_complete_ms'))} |",
        f"| Synthetic input to observable DOM | {fmt_metric(engine_stats.get('synthetic_input_to_observable_dom_ms'))} |",
        f"| Preloaded tab show/hide switch to frame | {fmt_metric(engine_stats.get('preloaded_tab_switch_to_frame_ms'))} |",
    ]
    if frame_stats:
        lines.append(f"| Animated frame interval | {frame_stats['median']:.2f} ms median (range {frame_stats['min']:.2f}–{frame_stats['max']:.2f}, {frame_stats['count']} intervals) |")
    baseline_path = ROOT / "docs" / "evidence" / "benchmark-results-baseline-pre-visibility.json"
    if baseline_path.exists():
        baseline = json.loads(baseline_path.read_text())
        lines += [
            "",
            "## Optimization checkpoint",
            "",
            "Baseline was measured before hidden tabs were marked invisible and reduced to 1×1 rendering surfaces. Same machine, fixture and 3-run harness, but before process-count/scroll metrics were added.",
            "",
            "| Live tabs | Baseline RSS | Final RSS | Change |",
            "|---:|---:|---:|---:|",
        ]
        for row in summary["rust"]["memory"]:
            base = next((item for item in baseline["summary"]["rust"]["memory"] if item["tabs"] == row["tabs"]), None)
            if base and base["rss_mib"]["median"] and row["rss_mib"]["median"]:
                delta = 100 * (row["rss_mib"]["median"] - base["rss_mib"]["median"]) / base["rss_mib"]["median"]
                lines.append(f"| {row['tabs']} | {base['rss_mib']['median']:.1f} MiB | {row['rss_mib']['median']:.1f} MiB | {delta:+.1f}% |")
        lines.append("")
        lines.append(f"Raw baseline: `{baseline_path.relative_to(ROOT)}`.")
    lines += [
        "",
        "## Interpretation and limits",
        "",
        "- Visible-window startup strongly favors this project because its chrome appears before the engine has painted a page. Use render-beacon rows for a more meaningful comparison, while remembering they are still not spec FCP.",
        "- Servo currently creates separate content processes and separate offscreen rendering contexts for live tabs in this architecture. RSS growth is therefore much steeper than Firefox/Zen's process-sharing and tab-unloading behavior.",
        "- Upstream Zen's 50-tab RSS can be lower than its 20-tab RSS because Firefox reuses processes and unloads/throttles tabs. That is a real architectural difference, not a measurement mistake, although exact scheduling varies run to run.",
        "- The benchmark does not measure personal-account pages, media streaming, DRM, extensions, scrolling on a complex public site, energy, macOS or Windows.",
        "- Raw external results: `docs/evidence/benchmark-results.json`; raw engine results: `docs/evidence/engine-bench-results.json`.",
        "",
        "Reproduce with:",
        "",
        "```sh",
        "cargo build --release -p zen-browser",
        "DISPLAY=:0 python3 scripts/benchmark.py --runs 3 --output docs/evidence/benchmark-results.json",
        "DISPLAY=:0 cargo run -p zen-tests --bin engine-bench > docs/evidence/engine-bench-results.json",
        "python3 scripts/render-benchmark-report.py docs/evidence/benchmark-results.json docs/evidence/engine-bench-results.json",
        "```",
    ]
    (ROOT / "docs" / "BENCHMARKS.md").write_text("\n".join(lines) + "\n")
    print(graph)


if __name__ == "__main__":
    main()
