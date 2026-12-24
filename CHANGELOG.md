# Changelog

## Unreleased

### Added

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

### Fixed

- Servo surfman context destruction no longer panics.
- `<select>` embedder controls remain open on focus after a narrow vendored `servo-script` upstream fix.
- Frames are copied only when dirty rather than on every UI pump.
- Hidden background tabs are marked invisible to Servo and reduced to 1×1 rendering surfaces until shown again.
- Address-bar Ctrl+L selects existing text and programmatic navigation no longer leaves stale autocomplete open.
- `javascript:`/`vbscript:` typed into the address bar is blocked.
- Escape closes command-palette/panel/find overlays.
- New windows spawn independent browser processes because Servo cannot initialize independent global runtimes in one process.

### Known limitations

- Linux Servo sandbox is unstable and disabled by default.
- Persistent cookies/localStorage across engine restart are unreliable in Servo 0.9.
- Downloads, extensions, DevTools, DRM, synchronized multi-window state, complete media playback and platform accessibility integration are missing or engine-limited.
