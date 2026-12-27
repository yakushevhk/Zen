# Changelog

## Unreleased

### Added

- Separate persistent profile/window prototype: explicit `--context NAME` opens an independently owned profile root and Servo runtime with real loopback-verified cookie/localStorage/memory-cache/browser-state separation, restart persistence, scoped deletion and private non-persistence. The menu/palette/Ctrl+Alt+I entry uses the fixed `isolated` context, is disabled in private windows, accurately warns that all normal tabs in the window share that profile, and never claims a security boundary or per-tab container isolation. Ordinary new windows spawned inside a context remain in that context and use the primary-writer/read-only ownership protection.
- Zen parity closure: horizontal single-toolbar omnibox matching upstream's compact layout, exact Linux workspace/tab Zen shortcuts, private/blank/little window launch modes, configurable Shift/Ctrl/Alt Glance trigger, persisted custom tab labels, truthful partial media muting for page audio/video elements, explicit workspace delete confirmation, workspace rename flow, clamped native context menus, transient status messages and consented text-only downloads.
- Security flag hardening: strict tri-state parsing for all security environment flags — only exactly `1` enables; `ZEN_UNSAFE_ALLOW_REMOTE=0`/empty/junk no longer enable remote access through the presence check (regression-tested) and invalid values surface in the chrome warning strip. A requested OS sandbox is never treated as attested: `sandbox_active` no longer participates in the network permission decision, remote always requires the explicit unsafe opt-in, and the warning strip discloses requested-vs-attested posture. Corrected a documentation error: the Servo 0.9 WebSocket handshake DOES pass through the resource interception hook — remote WebSocket connections are denied before connecting (hermetic regression: loopback WS opens, non-loopback WS is blocked with no handshake reaching the probe server).

- Renderer-crash containment: killing a content process no longer aborts the whole browser (upstream constellation crash-page replacement recursion overflowed the constellation stack); the crash is surfaced in-tab with the exact exit status and reload rebuilds the webview in a fresh content process.

- Rust workspace with independent state/profile/platform/engine/UI/test crates.
- Native GPUI/Ely browser chrome with vertical tabs, workspaces, command palette, panels, settings, compact modes, theme switching and keyboard shortcuts.
- Servo 0.9 embedding adapter with offscreen surfman rendering, navigation, resize, input, focus, multiple tabs, permission mediation, embedder controls and multiprocess support.
- Session restore and crash recovery markers.
- Split view for 2-4 live pages with horizontal/vertical/grid draggable resizing.
- Glance overlay backed by a real engine tab.
- Explicit private executable mode using an ephemeral profile.
- Controlled browser fixture and engine integration tests.
- Public WPT DOM smoke subset.
- Linux benchmark harness comparing startup/render beacon/RSS/process count/load/idle/scroll CPU with upstream Zen.
- Explicit export/reset-permission/clear-data controls.
- Zen-style native visual redesign: client-decorated frame, graphite/light design tokens, compact domain/security address pill, centered address suggestions, flattened workspace sections, resizable sidebar, polished split pane headers, compact edge reveal and native settings controls.
- Real Servo favicon decoding/rendering in tab rows with safe fallback icons.
- Fail-closed security posture: engine-level remote-navigation gate (loopback/local only by default) enforced in both the constellation hook and embedder paths, persistent unsandboxed warning strip, deliberate per-launch `ZEN_UNSAFE_ALLOW_REMOTE=1` opt-in, contradictory sandbox flags refuse engine startup, honest rename of the misleading security-default test.
- Command palette UX: shared open/close state with fresh query on every open, Up/Down/Enter/Escape keyboard navigation with visible selection, responsive centered width on narrow windows, command hints, focus returned to web content on close.
- Native tab groups: workspace-scoped create/rename/ungroup that never closes pages, collapsible sidebar headers with member counts, palette and drag-and-drop assignment, pinned/essential/cross-workspace exclusions, close/undo/normalize/migration validation, and auto-expand for active or split-visible members.
- Native Glance lifecycle rework: single owner+generation teardown through one close path covering replacement, close button, Escape, opener close/navigation, workspace switch, promote and split; redirect-aware promote opens the actual final URL in a new tab without clobbering the opener or unrelated active tabs; ephemeral view resizes with the window and the overlay clamps inside narrow/short viewports.
- Find in page correctness: per-query generation fencing keyed to the originating tab so late async results from an older query, a previous tab or before a navigation are discarded; invalidation on tab switch/close/navigation; truthful loading/zero/error states; Enter steps to the next match and previous/next buttons only enable with real matches; responsive bar width; focus returns to web content on close.
- Bounded inactive-tab lifecycle/hibernation, now an explicit opt-in setting (default off, old settings migrate to off) with mid-check invalidation on setting toggle, tab activation/split or navigation; pinned, media, visible-split and unknown-iframe exclusions, explicit sleeping state and lazy reload semantics. Unsaved-form protection is a documented best-effort in-page heuristic (document-start input/change tracking via Servo user scripts plus DOM snapshot comparison), not engine-verified dirty state.
- Controlled hibernation, same-viewport scroll and Servo render-pipeline benchmark harnesses.
- Web dialog and embedder-control ownership rework: every control is owned by exact tab + document generation + unique control id, the rendered dialog is bound to that id at click time instead of "first control of whatever tab is active", prompt input is seeded once per presented control rather than overwritten by queued background-tab prompts, per-tab queues are bounded at 8 with excess dismissed, navigation/tab close/switch invalidate stale controls through generation fencing, the detached file chooser may only submit while its authorization token (control id + tab + generation + active tab) is still valid, cached permission auto-allow now applies the same staleness fencing as the manual response path, and beforeunload navigations surface a native Stay/Leave dialog (Escape stays, explicit tab close counts as leave) instead of being unconditionally allowed.
- State-preserving tab lifecycle: one eligibility predicate for suspension excludes visible/pinned/essential/loading/crashed tabs and any tab with a live modal dialog, presented native control, in-flight file picker, pending permission request, beforeunload dialog or Glance ownership, revalidated immediately before the destructive close; suspension safety probes expire after a bounded 10s with the tab kept awake and a blocked reason instead of a forced discard; manual per-tab Sleep from the tab-row hover controls with explicit confirmation when the probe finds unsaved state, and a suspended moon indicator on sleeping tabs.
- Resilient session recovery: session saves return real errors and keep the dirty flag with visible retry/backoff instead of clearing it, a clean shutdown is only marked when the session actually reached disk, stopped hibernation reloads are distinguished from successful ones (scroll position kept, truthful retry status), scroll offsets of sleeping tabs persist across restarts bounded and validated per exact tab+URL (never form or DOM content, private tabs never hit disk), and the last active tab per workspace is persisted, migrated and validated on load.
- Staged atomic import: the chosen file is read exactly once into an immutable, bounded, validated payload with a sha256 digest shown in the confirmation modal; confirmation applies only the staged in-memory copy (the file is never reread, so replacing or deleting it after preview cannot change what is imported); canonical URL dedup (case-insensitive host, fragment stripped, default ports normalized) across JSON and HTML with exact added counts; HTML over-limit rejection now happens before any state mutation.
- Process-model hardening: vendored `servo-constellation` now surfaces renderer death — a killed or crashed content process is attributed to its script event loop and reported as a crash to every affected tab (upstream silently reaped the process and left a frozen frame masquerading as a live page); content-process spawn failures (missing/unexecutable browser binary) propagate as user-visible crash errors instead of panicking the constellation thread or hanging a blank tab.
- Filesystem/protocol boundary enforcement: web content can no longer navigate frames to `file:` URLs or load `file:` subresources (regression-proven fail-before: a loopback page could read `/etc/passwd`), and content-initiated `data:` top-level navigation is denied matching reference-browser anti-spoofing; embedder-typed `file:`/`data:` URLs and `data:` subresources stay working.

### Added

- Theme and zoom correctness: explicit dark/light now reaches pages in existing tabs via `prefers-color-scheme` and is inherited by tabs created afterwards (engine records the current theme and applies it at webview creation), startup honours the saved mode, and per-tab zoom persists across restart for restored tabs.
- Web fullscreen: Servo's `notify_fullscreen_state_changed` is now forwarded to the UI (previously the delegate callback was a no-op and the engine event was never emitted), and browser chrome (sidebar) hides while a page is fullscreen so content fills the window.

### Fixed

- New tabs no longer concatenate typed URLs onto `about:blank`; blank editors stay empty and Ctrl+L replacement works in the horizontal omnibox.
- Creating or selecting an empty workspace now creates a usable blank tab instead of leaving the browser in a “No open tab” state.
- Toolbar drag regions no longer swallow menu/button clicks, context menus clamp inside the viewport, workspace rename input no longer appends typed text to the old name, and transient status text no longer covers the workspace footer indefinitely.
- Manual tab sleep could never complete while automatic hibernation was off (the default): in-flight probe results were discarded every tick as opt-in-stale even for user-initiated sleeps, which are independent of the opt-in.
- Tab-row control clicks activated the tab first: row activation runs on mouse-down while controls act on click, so by the time the Sleep or close control ran the tab had already become visible and every guard correctly refused; control presses now stop mouse-down propagation.
- Servo surfman context destruction no longer panics.
- `<select>` embedder controls remain open on focus after a narrow vendored `servo-script` upstream fix.
- Frames are copied only when dirty rather than on every UI pump.
- Mouse input coordinates now account for the unsandboxed warning strip: the strip has a fixed height included in the content origin, so clicks land on the intended page element instead of offsetting downward.

- Hidden background tabs are marked invisible to Servo and reduced to 1×1 rendering surfaces until shown again.
- Address-bar Ctrl+L selects existing text and programmatic navigation no longer leaves stale autocomplete open.
- `javascript:`/`vbscript:` typed into the address bar is blocked.
- Escape closes command-palette/panel/find overlays.
- New windows spawn independent browser processes because Servo cannot initialize independent global runtimes in one process.
- Ctrl+L now works reliably while the collapsed domain label is visible because the real input remains mounted underneath it.
- Escape in the address field restores the active URL, closes suggestions and returns focus instead of leaving a partial query in split pane headers.
- Duplicate suggestions and duplicate binary settings choices are removed; search-engine choices persist URL templates rather than labels.
- Restored split groups recreate every live pane rather than leaving non-active panes empty.
- Glance split keeps the source page beside the preview target instead of pairing the target with an unrelated workspace tab.
- Shift-selected horizontal/vertical splits can now use three or four panes instead of being artificially limited to two.
- Removed the full-viewport blurred drop shadow after regression measurement showed a large software-rendering cost on llvmpipe; the content pane keeps its radius, border and layered background contrast.
- Workspace switching remembers the active tab of each space during the running session.
- Browser overlays and Escape dismiss Servo context/select controls; the root Ely focus scope restores keyboard focus after transient inputs close.
- Explicit light/dark browser chrome no longer forces an inverse web color scheme onto pages; system mode remains host-driven.
- Pending GPUI tooltips are cancelled when their control is pressed, preventing a tooltip from sticking over the browser menu.
- Downloads chrome is scoped accurately: supported explicit-consent text saves are available, while binary/download-attribution support remains blocked rather than being cosmetically claimed.
- Frames are read back directly in GPUI-compatible BGRA byte order where supported, removing the browser's extra red/blue CPU swap; RGBA conversion remains the fallback.

### Known limitations

- Linux Servo sandbox is unstable and disabled by default.
- Persistent cookies/localStorage are verified only for the controlled clean-shutdown fixture lifecycle; broader storage types and crash-time flush guarantees remain uncertain in Servo 0.9.
- Suspended tabs are lazy reloads, not true session restoration: back/forward and in-page JavaScript state are not preserved because Servo 0.9 exposes no supported session-state reinstantiation API.
- Per-tab containers, downloads beyond supported explicit text saves, extensions, DevTools, DRM, synchronized multi-window state, complete media playback and platform accessibility integration are missing or engine-limited. The separate-profile prototype is not container isolation.
