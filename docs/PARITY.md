# Feature and Zen parity matrix

Statuses:

- **works-verified**: exercised in the real GUI or a controlled engine integration test during this project.
- **implemented-partial**: code exists and some behavior is visible/working, but the full UX or edge cases are not complete/verified.
- **engine-limited**: blocked or unreliable because of Servo 0.9.
- **missing**: no honest implementation.

This matrix compares UX concepts, not source code/assets. It does not claim official Zen compatibility.

| Feature | This browser | Notes/evidence |
|---|---|---|
| Native desktop UI | works-verified | GPUI/Ely Linux client-decorated window opened and driven on `DISPLAY=:0`; browser chrome is native Rust UI, not HTML/webview. |
| Real web rendering | works-verified | Servo renders controlled fixture; JS/DOM/forms/link navigation verified. |
| Rust-first engine | implemented-partial | Servo is Rust-first but not a complete replacement for Gecko/Chromium/WebKit. |
| Vertical tabs | works-verified | compact resizable sidebar, favicons/titles, close-on-hover, active state, scrolling tab list and real switching; see `redesign-dark-normal.png`. |
| Tab reorder | implemented-partial | drag payload/reorder implemented; broader edge cases not exhaustively verified. |
| Pinned/essential tabs | implemented-partial | visually separated pinned/essential section with live pages verified; not all upstream behaviors replicated. |
| Tab groups | implemented-partial | state field exists; full visual grouping UX is incomplete. |
| Workspaces | works-verified | flattened active workspace row, bottom switcher/add control, drag tab to workspace and runtime per-workspace active-tab memory verified. |
| Workspace containers/profiles | missing | model has container field but no isolated container implementation. |
| Command palette/tab search | implemented-partial | opens centered palette, searches tabs/bookmarks/history and commands; focus recovery after close is verified. |
| Address autocomplete | implemented-partial | centered Ctrl+L suggestions match bookmarks/history/open tabs, deduplicate results and support ArrowUp/ArrowDown/Enter/Escape; no external suggest service. |
| Back/forward/reload/stop | works-verified | wired to Servo navigation; back/forward depends on engine session history correctness. |
| New/close/reopen tab | works-verified | shortcuts and sidebar controls; reopen uses serialized closed-tab stack. |
| Multi-window | implemented-partial | Ctrl+N spawns an independent process/window and Ctrl+Shift+W closes the current window, verified in `docs/evidence/multiwindow-processes.png`; windows do not synchronize state. |
| Private browsing | implemented-partial | separate ephemeral process/profile verified; owner-only unique root is removed after clean exit, crash test left zero files, and private cookie/storage isolation test passes. Popup/private inheritance is fixed on the ready branch. Persistent non-private engine storage semantics remain limited. |
| Session restore | works-verified | restart and `kill -9` crash-restore manually verified. |
| Split view up to 4 live pages | works-verified | two/three/four live controlled/public panes with per-pane headers/layout controls verified; see `redesign-split.png`, `redesign-split-three-panes.png` and `redesign-grid-four-panes.png`. |
| Split resize | works-verified | horizontal/vertical dragging was already verified; grid column/row dragging is implemented and visually verified in `docs/evidence/grid-resize-drag.png`. |
| Glance | implemented | modifier-click overlay opens a real engine-backed page with dimmed backdrop; single owner teardown covers replacement, Escape, close button, opener close/navigation, workspace switch, promote and split with no orphaned engine tabs (100-cycle zero process/fd delta); promote/split use the redirect-aware final URL in a new tab without clobbering the opener; overlay clamps inside narrow/short viewports and the ephemeral view resizes with the window. In-overlay interaction with the previewed page is not routed (read-only preview). |
| Compact mode | implemented-partial | hidden sidebar and edge-hover overlay verified; behavior is simpler than upstream compact-mode customization. |
| Keyboard shortcuts | works-verified | core mappings documented in README/source; not full upstream set. |
| Native menus/context menus | implemented-partial | app menu and link context menu exist; full page/image/tab context menus incomplete. |
| Bookmarks | implemented-partial | toggle/list/search/export support; no rich folders/editing UX. |
| History | implemented-partial | shell history records completed navigations and panel/search. |
| Downloads | engine-limited | menu row is visibly disabled/unsupported; no fake entries. Servo 0.9 lacks HTML download attribution/download manager API. |
| Find in page | implemented | engine evaluation with per-query generation fencing keyed to the originating tab (late async results from older queries, previous tabs or before navigation are discarded), invalidation on tab switch/close/navigation, truthful loading/zero/error states, Enter steps to next match, previous/next buttons enabled only with real matches, responsive width, focus returned to web content. Shift+Enter backward stepping is unavailable because Ely's input event carries no modifiers; full match highlighting depends on Servo's `window.find` rendering. |
| Zoom | implemented-partial | per-tab zoom forwarded to engine at 80/100/150% verified on loopback fixture; zoom persists across restart for restored tabs. |
| Fullscreen | implemented-partial | web fullscreen (`requestFullscreen`) events forwarded from Servo and sidebar chrome hides so content fills the window; explicit OS-window fullscreen, fullscreen video behavior and pane-header hiding are not implemented. |
| Light/dark/system themes | implemented-partial | explicit dark/light reaches pages via `prefers-color-scheme` in existing tabs and is inherited by tabs created afterwards; startup honours the saved mode; system mode observes host appearance, while platform integration remains limited. |
| Settings/profile UI | implemented-partial | settings panel plus scoped destructive confirmations, native export/import chooser integration and reset-permission confirmation; no full profile manager. |
| Camera/mic/geolocation/notifications prompts | implemented-partial | permission mediation UI exists; geolocation/notification prompt verified. Device capture itself depends on Servo/platform support. |
| Per-site permissions | implemented-partial | ready branch binds prompts to originating tab/top-level normalized origin including port, rejects stale navigation/tab-close responses, and persists per-origin decisions; exact iframe origin is unavailable in Servo 0.9. |
| Cookie/storage isolation | implemented-partial | private memory-only storage passes; controlled persistent cookies/localStorage survive three clean restarts, remain isolated by profile/origin, and explicit clearing persists. Broader storage types/crash flush are not claimed. |
| Certificate error page | implemented-partial | self-signed TLS fails closed and shows a clear vendored Servo warning without an override button; see `docs/evidence/ready-p0d-tls-warning.png`. Servo does not expose cert state for a browser-chrome security verdict. |
| Clear browsing data | implemented-partial | ready branch requires explicit confirmation, supports scope/time-range for browser history, keeps bookmarks unless selected, persists in-memory deletion immediately, and honestly labels Servo site-data deletion as requested because no completion callback exists. |
| Import/export | implemented-partial | export/import use GPUI/xdg-desktop-portal file chooser requests; import is staged atomically — file read once into an immutable validated payload with sha256 digest, confirmation applies only the staged copy (no reread, no TOCTOU), canonical dedup with exact counts, over-limit/malformed rejection before any mutation; settings opt-in/sanitized. Portal end-to-end could not be evidenced on this VM because the portal bus is absent; failure is visible and no fallback path is used. |
| Accessibility/focus keyboard | implemented-partial | focus handles/keyboard shortcuts exist; platform accessibility tree missing. |
| HiDPI | implemented-partial | scale forwarded to renderer; only one Linux display environment verified. |
| Loading/error/empty states | implemented-partial | redesigned empty state and load failures visible; upstream-quality error pages are incomplete. |
| Favicons/titles | implemented-partial | titles verified; bounded engine-provided data PNG/SVG favicons render in tab rows when exposed, with neutral local fallback for missing/unsupported icons and no independent raw favicon network fetch. |
| Scrolling | works-verified | real page scrolling/input exercised. |
| Video/media | engine-limited | control UI responded visually in manual test, but timestamp did not advance in one run; not claimed as working. |
| DevTools | missing | no verified embedding API integration. |
| Extensions | missing | no verified engine capability. |
| DRM | missing | intentionally no bypass; Servo does not provide mainstream DRM parity. |
| Automatic updates | missing | none. |
| macOS/Windows support | untested | no claim; only Linux/X11 session was exercised. |
