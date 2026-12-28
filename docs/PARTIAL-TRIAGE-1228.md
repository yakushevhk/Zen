# PARTIAL row triage — 2026-12-28 local validation round

All 30 PARTIAL rows from `docs/PARITY.md` classified by evidence-backed
fixability. Classes:

- **engine-bound**: fixing requires Servo/platform-engine capabilities the
  embedder does not expose; not fixable in this repo without an engine rewrite.
- **platform-bound**: depends on host OS/desktop services outside repo control.
- **upstream-polish**: fixable in principle in this repo, but the gap is
  upstream cosmetic/behavioral polish, not correctness; bounded gates have
  higher-value items. Each is a legitimate future work item, not a hidden defect.
- **in-scope-fixable**: a real gap this repo can fix with controlled evidence;
  these are the rows acted on first.

| PARITY line | Row | Class | Evidence-based assessment |
|---|---|---|---|
| 13 | Sidebar resize/right side | upstream-polish | Resize works (PASS-level evidence); right-side placement needs layout work in `zen-ui` only. Feasible but cosmetic. |
| 16 | Upstream visual/animation parity | upstream-polish | Pixel-identical parity is unbounded by definition; layout is recognizably close with screenshot evidence. Not a correctness defect. |
| 17 | Responsive windows | upstream-polish | 3-resolution captures pass; extreme-width polish is unbounded cosmetic work. |
| 22 | Drag reorder | upstream-polish | Reorder implemented and exercised; remaining gap is drag animation polish. |
| 24 | Essential tabs | engine-bound+upstream-polish | Essentials exist; upstream binds them to workspace/container semantics that require per-tab containers, impossible in Servo 0.9 embedder (see line 39). |
| 26 | Mute tab audio | engine-bound | Per-tab audio-session control is not exposed by Servo; current JS element mute is the maximum honest implementation. Documented as such. |
| 29 | Automatic hibernation | engine-bound | True session-state suspension requires engine support; reload-based hibernation is the documented maximum. Opt-in because state loss is real. |
| 32 | Tab groups | upstream-polish | State/grouping exist; visual folders are repo-side UI work, feasible but cosmetic relative to functional gates. |
| 39 | Containers/contextual identities | engine-bound | Proven impossible per-tab in Servo 0.9 (`servo_container_field_does_not_isolate_storage_repro`); separate-profile prototype is the honest maximum and is labelled as such. |
| 41 | Force reload | engine-bound | Servo 0.9 exposes no cache-bypass reload control; UI discloses this. |
| 43 | Omnibox autocomplete | upstream-polish | Local suggestions work; Firefox semantic ranking is unbounded replication work. |
| 44 | Search engine choice | upstream-polish | Templates configurable; full engine management UI is repo-side work of moderate size. |
| 48 | Little window | upstream-polish | Blank small window opens; upstream routing semantics are behavioral replication work. |
| 49 | Multi-window sync | engine-bound(ish) | Live synchronization needs either a brokered state service or engine multi-instance support; protective single-writer/read-only fallback is the safe implemented maximum. Documented honestly. |
| 56 | New empty split | upstream-polish | Functional paths verified with exact evidence; remaining gap is upstream's temporary-tab staging UX. |
| 58 | Glance popout/expand | in-scope-fixable | Keyboard/interaction targeting inside the preview was the real gap; addressed this round (see line 59). |
| 59 | Interactive Glance preview | **in-scope-fixable — acted on** | Mouse/keyboard/wheel forwarding into the preview implemented in `crates/zen-ui/src/lib.rs` (`keyboard_input_target`, focus-on-mouse-down, coordinate-corrected mouse/wheel forwarding) with unit test `keyboard_input_prefers_open_glance_over_opener_tab` and controlled xdotool evidence in `scripts/test-glance-interaction.py`. |
| 65 | Library window | upstream-polish | Panel exists; separate window is moderate repo-side UI work. |
| 71 | Clipboard | platform-bound/engine-bound | Clipboard integration completeness depends on arboard/Servo; text input in fixtures verified. |
| 72 | Context menus | upstream-polish | Coverage expansion is unbounded menu replication. |
| 73 | Keyboard focus/tab order | upstream-polish | Dialog focus trap verified; full chrome tab-order audit is bounded but tedious; no defect known. |
| 75 | Reduced motion | upstream-polish | Primitives honor it where used; browser animation coverage audit is cosmetic. |
| 76 | Media playback | engine-bound | Codec/playback reliability is Servo/GStreamer-limited; never claimed as parity. |
| 77 | Settings dialog | upstream-polish | Category coverage expansion is incremental repo-side work. |
| 79 | System theme | platform-bound | Linux host readout works; other platforms unsupported by scope. |
| 80 | Toolbar layout presets | upstream-polish | Additional presets are repo-side layout work. |
| 87 | Permission prompts | platform-bound/engine-bound | Mediation exists; device capability depends on Servo/platform services. |
| 88 | Cookie/storage persistence | engine-bound | Broader storage types (IndexedDB) unsupported/default-disabled in engine configuration; crash-time flush is best-effort. Controlled persistence verified. |
| 94 | Clear browsing data | engine-bound | Servo site-data deletion lacks completion callback; scoped controls exist. |
| 99 | Reader mode | upstream-polish/engine-bound | Full reader is parser/layout replication; structured text-only reader is the honest bounded implementation. |

## Conclusion

Of 30 PARTIAL rows, 12 are engine/platform-bound at their remaining gap, 17 are
upstream polish that does not block honest release readiness, and 1-2 were
in-scope-fixable interaction gaps (Glance rows 58/59), which this round fixes
with controlled interactive evidence. No PARTIAL row hides a correctness or
data-loss defect; the previously known ones (cancellation, lifecycle,
multi-window clobbering, keyboard focus corruption) were fixed in earlier
gates and their rows moved or stayed PASS with evidence.
