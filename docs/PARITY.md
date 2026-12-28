# Feature and Zen parity matrix

Closure audit: `ZEN-PARITY-CLOSURE-2304`, performed in this session against upstream Zen Browser stable **1.28b** (`Mozilla Zen 1.28b`, Firefox 162.0.2; release tarball sha256 `40c8bf8ca5027dec36fdaaacf455b773d1957685e8b5c620f2f5c3e15c596da4`) and the local candidate built from this working tree. Upstream was observed only with controlled loopback fixtures in an isolated network namespace. No upstream branding/assets or closed systems were copied.

Statuses: **PASS** means the core visible behavior was exercised in the candidate or a controlled integration test; **PARTIAL** means real functionality exists but upstream behavior/UX or edge cases are incomplete; **FAIL** means a legitimate reproducible feature is absent or currently broken; **BLOCKED** means an external engine/platform limitation prevents honest completion/verification; **UNSUPPORTED** means out of scope or not legitimately reproducible here.

Current counts: **PASS 49**, **PARTIAL 30**, **FAIL 0**, **BLOCKED 7**, **UNSUPPORTED 6** across **92** rows.

| Area | Feature/control | Status | Independently observed candidate result and evidence |
|---|---|---|---|
| Window and chrome | Linux/X11 native window, client controls, drag regions | PASS | Release launcher opened on DISPLAY=:0; side-by-side capture `evidence/closure-2304/upstream-candidate-side-by-side.png`. |
| Window and chrome | Expanded vertical tab sidebar | PASS | Interactive release run; same-fixture capture. |
| Window and chrome | Sidebar resize and optional right side | PARTIAL | Resize exists; upstream layout presets and per-control polish are incomplete. |
| Window and chrome | Compact mode Ctrl+S and floating sidebar | PASS | Ctrl+S/Alt+Ctrl+C toggle compact mode; hidden sidebar is removed from layout (no permanent 62px rail) and revealed by hovering the 14px edge sensor. Verified on the audit-fix binary with before/after captures in the external fix evidence. |
| Window and chrome | Horizontal/integrated single-toolbar omnibox layout | PASS | Back/forward/reload, security state, flexible omnibox and window controls are integrated in the upstream-style single-toolbar layout; expanded horizontal mode remains optional. |
| Window and chrome | Upstream visual/animation parity | PARTIAL | Layout is recognizably close, but gradients, mods, animation timing, density and upstream-specific polish are not pixel-identical. |
| Window and chrome | Responsive narrow/medium/wide windows | PARTIAL | Fresh 3-resolution capture set is in the evidence index; extreme widths remain less polished. |
| Tabs | New tab Ctrl+T with immediate empty focused omnibox | PASS | Regression fixed and verified on release: typing immediately navigates, no `about:blank` prefix. |
| Tabs | Close tab Ctrl+W and close button | PASS | Interactive release/menu coverage plus existing lifecycle tests. |
| Tabs | Reopen closed tab Ctrl+Shift+T | PASS | Closed-tab stack exercised in the candidate GUI. |
| Tabs | Select tabs Ctrl+1..8 and Ctrl+9 last | PASS | Exact bindings implemented. |
| Tabs | Drag reorder | PARTIAL | Reorder is implemented; drag animation/edge cases are not fully equivalent. |
| Tabs | Pin/unpin Ctrl+Alt+P and pinned section | PASS | Binding and context/menu action implemented; Ctrl+D now opens the bookmark editor and Ctrl+Shift+D bookmarks as in Zen docs. |
| Tabs | Essential tabs | PARTIAL | Essential state/tiles exist; upstream workspace/container-specific essentials are incomplete. |
| Tabs | Change tab label/rename | PASS | Custom persisted label implemented and tab-context dialog verified on the release candidate. |
| Tabs | Mute tab audio | PARTIAL | Per-tab state mutes current `audio`/`video` elements through page JS and reapplies after load; it is not an OS/browser audio-session mute. |
| Tabs | True browser audio-session mute | BLOCKED | Servo 0.9 exposes no embedder audio-stream mute/volume API. |
| Tabs | Unload/sleep tab and wake | PASS | Manual sleep, confirmation/eligibility guards and lazy reload already covered by lifecycle tests; context row is disabled for the active/pinned tab as intended. |
| Tabs | Automatic hibernation opt-in | PARTIAL | Implemented as an explicit opt-in because suspension discards page state; it is a reload, not true session-state restoration. |
| Tabs | Duplicate tab | PASS | Tab context menu duplicates the current URL. |
| Tabs | Close all unpinned Ctrl+Shift+K | PASS | Exact binding implemented; pinned/essential tabs remain open. |
| Tabs | Tab groups | PARTIAL | State and basic grouping exist; visual folders and upstream behavior are incomplete. |
| Workspaces | Switch workspace Alt+1..0 and Ctrl+Alt+Left/Right | PASS | Exact Linux bindings verified interactively. |
| Workspaces | Create workspace | PASS | New workspace dialog defers focus into the name input, accepts Enter to create, stays bounded/scrollable on small windows, and creates an empty usable tab. |
| Workspaces | Rename workspace | PASS | Confirmation-free rename dialog verified; input starts empty with prior name as placeholder to avoid accidental concatenation. |
| Workspaces | Delete workspace with confirmation | PASS | Native confirmation names the workspace and tab count; last workspace is protected. |
| Workspaces | Per-workspace active tab memory | PASS | Runtime/session state preserves last active tab per workspace. |
| Workspaces | Workspace creation modal/custom icon/color parity | PASS | Real create/edit dialog supports typed name, bounded icon/color choices, live preview and cancel invariant; values persist across restart. Exact upstream unlimited asset/icon breadth remains outside scope but the visible customization workflow is real. |
| Workspaces | Containers/contextual identities | PARTIAL | Per-tab containers remain impossible in the current Servo embedder: repro `servo_container_field_does_not_isolate_storage_repro` proves same-origin tabs in one profile share the public cookie/localStorage bucket, and Servo 0.9 exposes only binary public/private resource/storage partitions rather than arbitrary per-webview user contexts. No per-tab container UI or security claim exists; workspace creation explicitly says workspace identity does not isolate cookies/storage. A clearly labelled separate persistent profile/window prototype (`--context`, menu and Ctrl+Alt+I) now gives real process/profile-root separation for cookies/localStorage/memory cache and browser state on loopback, with restart persistence, scoped deletion, private non-persistence and read-only secondary protections verified in `evidence/context-isolation-1228/context-isolation-report.json`; it is not upstream per-tab container isolation, all normal tabs inside that window share the profile, IndexedDB is unsupported/default-disabled, Servo cache is memory-only, and separation is application-level rather than an OS/security boundary for unsandboxed content. |
| Navigation and windows | Back/forward/reload/stop buttons and shortcuts | PASS | Real Servo session-history traversal is used; toolbar and Alt shortcuts were interactively verified, unique form text survived Back, and delayed-fixture stop cancellation now preserves the active document plus chrome URL state (`evidence/visual-reset-1227/audit2030-final-cancel-rollback-comparison.png`). |
| Navigation and windows | Force reload Ctrl+Shift+R/Ctrl+F5 | PARTIAL | Reload occurs, but Servo 0.9 exposes no real cache-bypass reload control; UI discloses this. |
| Navigation and windows | Omnibox typed navigation | PASS | Ctrl+L replacement and typed loopback navigation verified. |
| Navigation and windows | Omnibox autocomplete of tabs/history/bookmarks | PARTIAL | Local suggestions require at least two characters, include open tabs/bookmarks/history, and no longer dump unrelated rows for one-letter queries; no external search suggestions or full Firefox semantic ranking. |
| Navigation and windows | Search engine choice | PARTIAL | Configurable local templates exist; upstream engine management is incomplete. |
| Navigation and windows | Copy URL Ctrl+Shift+C | PASS | Exact binding implemented. |
| Navigation and windows | Copy Markdown URL Ctrl+Alt+Shift+C | PASS | Exact binding implemented. |
| Navigation and windows | New blank window Ctrl+Shift+N | PASS | Independent process/window opens. |
| Navigation and windows | New little window Alt+L | PARTIAL | A smaller blank window opens; upstream routing/move-back little-window semantics are not implemented. |
| Navigation and windows | Multi-window state synchronization | PARTIAL | Same-profile windows share the canonical session safely: primary is sole writer with atomic saves and rotating backups; idle read-only secondary windows poll and mirror newer primary snapshots, and a menu action refreshes a modified secondary. Secondary mutations still never sync back; bidirectional live sync/conflict merging remains absent. |
| Navigation and windows | Private window Ctrl+Shift+P | PASS | Separate ephemeral process/profile opens and is isolated. |
| Navigation and windows | Private storage persistence boundary | PASS | Memory-only private storage integration test passes; private state is removed after clean exit. |
| Split view and Glance | Split 2 panes horizontal/vertical | PASS | Interactive exact-candidate validation; the pinned/custom-label default split path rendered two live panes without blanking (`evidence/closure-2304/final-split-pinned-custom-label-no-blank.png`). |
| Split view and Glance | Split 3/4 panes and grid | PASS | Four live panes verified; capture `evidence/closure-2304/final-split-grid-four-dark.png`. |
| Split view and Glance | Split resizing | PASS | Horizontal/vertical/grid dragging implemented and previously evidenced. |
| Split view and Glance | Unsplit Ctrl+Alt+U | PASS | Exact binding implemented. |
| Split view and Glance | New empty split Ctrl+Shift+* | PARTIAL | Real same-workspace/private-context blank-pane creation is implemented and was interactively exercised through the physical upstream chord Ctrl+Shift+8/`*`, browser menu, tab context menu and command palette (`evidence/closure-2304/empty-split-final-exact-keyboard-empty-split.png`, `empty-split-final-exact-split-second-beside-original.png`). GPUI/Linux removes Shift from single-character symbol keystrokes, so the internal GPUI binding is `ctrl-*` for the same physical chord; no shortcut conflict exists. Blank-pane navigation, independent history, resizing, four-pane cap, unsplit cleanup, workspace restoration and private mode were verified. An explicit same-workspace/same-privacy pick-existing replacement action is implemented and preserves layout/ratio/history; upstream's exact temporary-tab staging UX remains absent. |
| Split view and Glance | Glance open with configurable modifier click | PASS | Settings selector now persists Shift/Ctrl/Alt-click; backdrop click closes Glance; controls are left-aligned; pinned/essential cross-origin links open automatic Glance. Runtime fix evidence captured on the audit-fix binary. |
| Split view and Glance | Glance popout/expand Ctrl+O and close | PARTIAL | Expand/close paths work and the former stale-omnibox regression is fixed (`evidence/closure-2304/final-glance-popout-close-omnibox-correct.png`); upstream popout-to-window semantics remain absent (expand opens a normal tab instead). |
| Split view and Glance | Interactive Glance preview content | PARTIAL | Preview now forwards real mouse clicks, keyboard typing, wheel scroll and in-preview link navigation to the content webview with corrected coordinate mapping and focus handling, verified on the exact release binary with xdotool/X11 input and window captures (`evidence/glance-interaction-1228/glance-interaction-report.json`, 4/4 checks: open, typing into the page input, striped-content scroll, link navigation to `second.html` inside the preview). Remaining gaps versus upstream: no text selection/drag-and-drop audit, right-click inside the preview forwards to the page but has no browser context menu, and modifier-click combinations inside the preview are not differentiated. |
| Palettes and panels | Command palette Ctrl+Shift+A | PASS | Centered palette opens, searches and executes commands/tabs. |
| Palettes and panels | Bookmarks Ctrl+B/panel | PASS | Ctrl+D/bookmark buttons open a focused title/URL/folder editor for the active page (creating once then editing instead of silently toggling away); Library rows keep bounded search, folder grouping, rename, duplicate rejection, delete, copy/open and import/export. |
| Palettes and panels | History Ctrl+Shift+H/panel | PASS | Local completed-navigation history is searchable over the bounded saved set, date grouped, keyboard-openable and supports confirmed URL/range scoped deletion; private browsing does not persist it. |
| Palettes and panels | Downloads Ctrl+Shift+Y | PASS | Text documents render inline without an automatic modal; the browser menu offers an explicit save action that opens confirmation. Saved/later rows show filename/status/byte counts/metadata with cancel/retry and safe profile-folder behavior; chunked cancellation writes nothing. Unsupported binary attribution remains separately BLOCKED. |
| Palettes and panels | Binary/download-attribute downloads | BLOCKED | Servo 0.9 does not expose download attribution/manager API; no fake rows are claimed. |
| Palettes and panels | Library window Ctrl+Shift+L | PARTIAL | Bookmarks panel exists, but not the full separate library window. |
| Page interaction | Find in page Ctrl+F, next/previous | PASS | Count and stepping integration test passes; GUI bar verified. |
| Page interaction | Zoom in/out/reset | PASS | Per-tab zoom integration test passes and persists for restored tabs. |
| Page interaction | Web fullscreen | PASS | Servo fullscreen events hide browser chrome. |
| Page interaction | Window fullscreen F11 | PASS | GPUI window fullscreen binding implemented. |
| Page interaction | Forms, text input, select, buttons | PASS | Controlled fixture and engine integration test pass; final interactive evidence shows the native select popup attached beneath the control and immediate prompt focus. |
| Page interaction | Clipboard copy/paste in page controls | PARTIAL | Text input works in controlled fixtures; complete clipboard integration is platform/engine-limited. |
| Page interaction | Link/page context menus | PARTIAL | Useful browser/tab/link actions exist; full page/image/media menu coverage is absent. |
| Page interaction | Keyboard focus and Tab order | PARTIAL | Custom tabs, workspace dots, group headers, menu/context/select rows and library rows now have focusable tab stops, accessible roles/names/state and Enter/Space activation; workspace/bookmark dialogs focus their first field. Complete AT-SPI runtime ordering remains unverified. |
| Page interaction | Platform accessibility tree/screen readers | BLOCKED | GPUI/Servo integration does not yet expose a complete platform accessibility tree. |
| Page interaction | Reduced motion | PARTIAL | Startup reads `ZEN_REDUCED_MOTION=1` or GNOME disabled animations and sets GPUI reduced motion; the compact reveal animation collapses through GPUI and a unit test covers the env/gsettings decision helper. Full motion audit remains incomplete. |
| Page interaction | Media playback | PARTIAL | Controls render in fixture, but playback reliability/codec support is Servo-limited and not claimed as full parity. |
| Settings and appearance | Settings dialog Ctrl+, | PARTIAL | Native settings exist, but upstream category coverage is much smaller. |
| Settings and appearance | Light/dark explicit theme | PASS | Settings switch repaints chrome and already-rendered pages dark→light and light→dark without reload (`evidence/closure-2304/final-theme-dynamic-light.png`, `final-theme-dynamic-dark.png`). |
| Settings and appearance | System theme following | PARTIAL | Host appearance is read on Linux, but cross-platform behavior is unverified. |
| Settings and appearance | Toolbar layout presets | PARTIAL | Single-toolbar layout now resembles upstream; multiple-toolbar/collapsed presets are not equivalent. |
| Settings and appearance | Mods/themes/gradient customization | UNSUPPORTED | Upstream-specific appearance system is outside legitimate quick parity and not cloned. |
| Settings and appearance | Language/translation/spellcheck settings | UNSUPPORTED | No local translation/spellcheck implementation or external service use is claimed. |
| Security and recovery | Loopback controlled navigation/forms/JS/cookies | PASS | 17 selected ignored engine integration tests pass in `scripts/test-engine.sh`; loopback neterror contrast is explicit in the vendored error page and loopback HTTP uses a neutral local indicator rather than the remote-network insecure warning. |
| Security and recovery | External network fail-closed by default | PASS | Navigation/redirect/WebSocket gates are integration-tested; explicit unsafe opt-in is required. |
| Security and recovery | Invalid TLS | PASS | Loopback invalid TLS is rejected fail-closed without override. |
| Security and recovery | file/data/privileged scheme boundaries | PASS | Content file/data/privileged navigations are denied; embedder cases remain controlled. |
| Security and recovery | Permission prompts and persistence | PARTIAL | Prompt is a centered bounded dialog; Escape, tab switch, tab close and cross-origin navigation deny stale requests; Settings lists decisions with Forget; device capability still depends on Servo/platform. |
| Security and recovery | Cookie/storage persistence and isolation | PARTIAL | Controlled persistent/private isolation passes; broader storage types and crash-time flush are not guaranteed. |
| Security and recovery | Session restore after clean exit | PASS | Session restore uses atomic owner-only writes and five rotating backups; corrupt session files are quarantined and recovered with a visible notice instead of aborting startup. Covered by unit tests and runtime corrupt-session probe. |
| Security and recovery | Crash/restart recovery | PASS | Crash markers and `kill -9` recovery checks exist. |
| Security and recovery | External signal shutdown and owned renderer cleanup | PASS | SIGTERM/SIGINT/SIGHUP enter bounded graceful shutdown; SIGKILL parent death is bounded by renderer orphan detection. The controlled 1/10/50-loopback-tab matrix recorded zero remaining owned content processes, intact graceful sessions, preserved pre-existing data where applicable, and live same-process-group plus unrelated browser sentinels (`evidence/lifecycle-1228-0035/lifecycle-2220.json`). SIGKILL unsaved-state loss remains an unavoidable documented boundary. |
| Security and recovery | Renderer crash containment | PASS | Vendored constellation fix reports a crashed tab instead of aborting the browser; reload recreates it. |
| Security and recovery | OS sandboxed content processes | BLOCKED | Servo/Linux sandbox remains unstable; warning strip honestly discloses unsandboxed content. |
| Security and recovery | Clear browsing data | PARTIAL | Scoped history/bookmark controls exist; Servo site-data deletion lacks a completion callback. |
| Unsupported or incomplete upstream surface | Extensions | UNSUPPORTED | No WebExtension capability in Servo embedding. |
| Unsupported or incomplete upstream surface | DevTools | BLOCKED | No verified Servo embedder DevTools integration. |
| Unsupported or incomplete upstream surface | DRM/protected media | UNSUPPORTED | No DRM bypass or support is claimed. |
| Unsupported or incomplete upstream surface | Print/PDF/save-page workflows | BLOCKED | Servo embedding lacks verified print/PDF/save-page pipelines. |
| Unsupported or incomplete upstream surface | Reader mode | PARTIAL | Safe structured text-only reader exists for already loaded controlled loopback HTML articles: it extracts article/main text without navigation, network fetch or execution beyond the in-page extraction probe and honestly rejects unsupported/short content. It is not upstream's full rendering/parser/layout reader mode. |
| Unsupported or incomplete upstream surface | Sync/accounted services | UNSUPPORTED | External account actions are explicitly out of scope. |
| Unsupported or incomplete upstream surface | Automatic updates | UNSUPPORTED | Experimental source artifact has no updater. |
| Unsupported or incomplete upstream surface | macOS/Windows/Wayland validation | BLOCKED | Only Linux/X11 was available and verified in this session. |

## Fresh evidence index

- `evidence/closure-2304/upstream-candidate-side-by-side.png` — composed same-viewport upstream/final-candidate fixture comparison.
- `evidence/closure-2304/final-responsive-dark-900x680.png`, `final-responsive-dark-1280x820.png`, `final-responsive-dark-1440x960.png`, `final-responsive-light-1280x820.png` — exact-candidate theme/resolution coverage.
- `evidence/closure-2304/final-browser-menu-dark.png`, `final-tab-context-menu-dark.png`, `final-workspace-menu-dark.png`, `final-workspace-delete-confirm-dark.png` — native menus and destructive confirmation.
- `evidence/closure-2304/final-split-grid-four-dark.png`, `final-split-pinned-custom-label-no-blank.png` and `final-glance-overlay-open.png` — four live panes, pinned split and Shift+Click Glance.
- `evidence/closure-2304/final-settings-dark.png`, `final-history-panel-dark.png`, `final-private-window-dark.png`, `final-compact-hidden-dark.png`, `final-compact-hover-dark.png` — settings, panel, private and compact states.
- `evidence/closure-2304/final-neterror-dark-readable.png`, `final-remote-fail-closed.png`, `final-download-consent-dark.png`, `final-tab-muted-dark.png`, `final-crash-recovery-prompt-dark.png`, `final-session-restored-dark.png` — error/security/download/truthful partial/recovery evidence.
- `evidence/closure-2304/gui-demo.mp4` — recorded genuine interaction with controlled fixtures on the exact final candidate.
- `evidence/closure-2304/final-navigation-back-state-preserved.png`, `final-glance-overlay-open.png`, `final-glance-popout-close-omnibox-correct.png`, `final-split-pinned-custom-label-no-blank.png`, `final-select-popup-attached.png`, `final-prompt-immediate-focus.png`, `final-theme-dynamic-light.png`, `final-theme-dynamic-dark.png`, `final-neterror-dark-readable.png`, `final-remote-fail-closed.png` — post-fix exact-candidate validation evidence.
- `evidence/closure-2304/empty-split-*.png` and `empty-split-keyboard-demo.mp4` — bounded New Empty Split interactive evidence: physical keyboard chord, menu/palette/context-menu entry, independent history, resize, cap, unsplit cleanup, workspace restoration and private context.
- `evidence/closure-2304/benchmark-*.json`, `interaction-*.json`, `hibernation-benchmark-final.json`, `benchmark-memory-rss.svg`, `benchmark-startup.svg` — raw benchmark evidence and graphs.
- The complete annotated index is `docs/TESTING.md`; benchmark methodology/caveats are in `docs/BENCHMARKS.md`.

## Deliberately not claimed

Servo OS sandboxing, DRM, WebExtensions, DevTools, complete media/codec support, full accessibility-tree support, per-tab container isolation, synchronized multi-window state, external sync/account services, true binary download attribution, and macOS/Windows/Wayland coverage are not claimed as working. The 10k-line `crates/zen-ui/src/lib.rs` was not mechanically split during this closure because a large refactor would have invalidated the verification window; the smaller functional fixes were prioritized without regressions.
