# Readiness matrix

Baseline exact SHA: `549b66f2cfc6238a2772384c289584aadc208a14`. Branch: `ready/browser-readiness`.

Statuses: `VERIFIED` only with named test/evidence; `PARTIAL` means some real behavior exists; `BLOCKED` means an external/Servo constraint is documented; `NOT-STARTED` means no verified implementation in this branch. Machine-readable source: `docs/readiness.json`.

## P0 correctness/security readiness

| ID | Feature | Status | Code/test evidence | Next step |
|---|---|---|---|---|
| P0-A1 | Closed-tab stack bound/eviction order | VERIFIED | crates/zen-state/src/lib.rs:326<br>zen-state::tests::closed_tabs_evict_oldest_and_reopen_newest | verified in checkpoint 2e61908 |
| P0-A2 | History bound/eviction, privacy and canonical dedup | VERIFIED | crates/zen-state/src/lib.rs:544<br>zen-state::tests::history_evicts_oldest_and_keeps_latest<br>zen-state::tests::canonical_history_dedup_keeps_latest_position_and_title<br>zen-state::tests::private_history_is_not_recorded | verified in checkpoint 2e61908 |
| P0-A3 | Split references and ratio validation/migration | VERIFIED | crates/zen-state/src/lib.rs:326<br>crates/zen-state/src/lib.rs:488<br>crates/zen-state/src/lib.rs:511<br>crates/zen-state/src/lib.rs:614<br>crates/zen-profiles/src/lib.rs:86<br>zen-state::tests::split_rejects_duplicate_unknown_or_cross_workspace_tabs<br>zen-state::tests::split_ratios_are_positive_and_normalized<br>zen-state::tests::normalize_repairs_unknown_ids_private_history_and_split_ratios<br>zen-state::tests::deterministic_close_move_reopen_unsplit_regression_sequence<br>zen-profiles::tests::load_session_normalizes_migrated_state | verified in checkpoint 2e61908 |
| P0-B | Multi-window profile ownership/session restore correctness | VERIFIED | crates/zen-profiles/src/lib.rs:52<br>crates/zen-profiles/src/lib.rs:330<br>crates/zen-browser/src/main.rs:127<br>crates/zen-ui/src/lib.rs:3481<br>6 profile tests + 3 launch-state tests<br>GUI crash/start-fresh evidence | verified in checkpoint 6323ab6 |
| P0-C | Private inheritance and import/export privacy validation | VERIFIED | crates/zen-ui/src/lib.rs:105<br>crates/zen-ui/src/lib.rs:109<br>crates/zen-ui/src/lib.rs:601<br>crates/zen-ui/src/lib.rs:625<br>crates/zen-ui/src/lib.rs:741<br>crates/zen-ui/src/lib.rs:749<br>crates/zen-state/src/lib.rs:585<br>crates/zen-profiles/src/lib.rs:95<br>crates/zen-profiles/src/lib.rs:190<br>crates/zen-profiles/src/lib.rs:227<br>crates/zen-profiles/src/lib.rs:313<br>crates/zen-profiles/src/lib.rs:411<br>crates/zen-engine/src/lib.rs:272<br>vendor/servo-storage/client_storage.rs:676<br>14 profile/state/UI unit tests<br>private storage integration test<br>GUI popup and kill -9 zero-file evidence | verified in checkpoint 4db9ef3; wire preview/confirmation UI in P0-E |
| P0-D | TLS indicator, sandbox posture and permission origin binding | PARTIAL | crates/zen-engine/src/lib.rs:165<br>crates/zen-engine/src/lib.rs:296<br>crates/zen-engine/src/lib.rs:418<br>crates/zen-engine/src/lib.rs:768<br>crates/zen-ui/src/lib.rs:108<br>crates/zen-ui/src/lib.rs:521<br>crates/zen-ui/src/lib.rs:3496<br>crates/zen-ui/src/lib.rs:4707<br>crates/zen-state/src/lib.rs:704<br>crates/zen-profiles/src/lib.rs:490<br>vendor/servo-default-resources/resources/badcert.html:13<br>engine/state/UI unit tests + GUI HTTPS/TLS/two-port/stale-permission evidence | verified in checkpoint 4229da4; remaining exact iframe origin and stable sandbox are upstream-limited |
| P0-E | Destructive clear/import/export confirmation and truthful results | PARTIAL | crates/zen-ui/src/lib.rs:165<br>crates/zen-ui/src/lib.rs:3608<br>crates/zen-ui/src/lib.rs:3635<br>crates/zen-ui/src/lib.rs:3697<br>crates/zen-ui/src/lib.rs:3926<br>crates/zen-state/src/lib.rs:498<br>crates/zen-engine/src/lib.rs:576<br>crates/zen-profiles/src/lib.rs:223<br>zen-state/profile unit tests + GUI cancel/scoped-clear/portal-failure evidence | verified in checkpoint 623407d for clear/confirmation/import-validation subset; native portal completion and engine deletion completion remain externally constrained |
| P0-F | Persistent engine storage lifecycle | VERIFIED | crates/zen-tests/src/lib.rs:65<br>crates/zen-tests/src/lib.rs:113<br>crates/zen-tests/src/lib.rs:369<br>crates/zen-tests/src/lib.rs:435<br>crates/zen-engine/src/lib.rs:300<br>vendor/servo-storage/client_storage.rs:676<br>persistent 3-restart/two-profile/two-origin/clear integration + private memory-only integration | verified in checkpoint fab8d9c; broader storage types and crash-time flush explicitly unclaimed |
| P0-G | Frame loop, input queues and cleanup leaks | VERIFIED | crates/zen-ui/src/lib.rs:81<br>crates/zen-ui/src/lib.rs:98<br>crates/zen-ui/src/lib.rs:613<br>crates/zen-ui/src/lib.rs:636<br>crates/zen-ui/src/lib.rs:685<br>crates/zen-ui/src/lib.rs:961<br>crates/zen-engine/src/lib.rs:198<br>crates/zen-engine/src/lib.rs:497<br>crates/zen-engine/src/lib.rs:569<br>crates/zen-engine/src/rendering.rs:27<br>zen-ui mouse queue tests<br>zen-tests::tests::servo_500_open_close_soak_has_deterministic_cleanup<br>zen-tests::tests::servo_animation_frames_progress_on_refresh_driver<br>docs/evidence/ready-p0g-30min-soak.jsonl | verified in ccb3758: 500 open/close clean, 30-min open/close soak flat fds/threads/children with no positive RSS slope; active animation rendering cost remains P0-I |
| P0-H | Favicon provenance and font/rendering correctness | PARTIAL | crates/zen-engine/src/lib.rs:316<br>crates/zen-engine/src/lib.rs:319<br>crates/zen-engine/src/lib.rs:328<br>crates/zen-engine/src/lib.rs:847<br>crates/zen-ui/src/lib.rs:876<br>crates/zen-ui/src/lib.rs:1702<br>vendor/servo-script/dom/document/favicon.rs:193<br>vendor/servo-script/dom/window/window.rs:848<br>vendor/servo-script/dom/window/window.rs:859<br>vendor/servo-fonts/platform/mod.rs:83<br>zen-tests::tests::servo_favicon_data_svg_and_missing_fallback_behavior<br>zen-engine::tests::favicon_conversion_bounds_dimensions_bytes_and_formats<br>docs/evidence/ready-p0h-favicon-test.txt<br>docs/evidence/ready-p0h-multilingual-fonts-before.png<br>docs/evidence/ready-p0h-multilingual-fonts.png<br>docs/evidence/ready-p0h-mdn-icons.png | verified favicon/font subset in checkpoint ccb3758; MDN mask-image remains upstream-limited |
| P0-I | Tab hibernation/rendering performance readiness | NOT-STARTED | — | implement in P0 order |

## Baseline parity rows imported for re-audit

| ID | Feature | Baseline status | Current result/evidence |
|---|---|---|---|
| PARITY-001 | Native desktop UI | VERIFIED | GPUI/Ely Linux client-decorated window opened and driven on `DISPLAY=:0`; browser chrome is native Rust UI, not HTML/webview. |
| PARITY-002 | Real web rendering | VERIFIED | Servo renders controlled fixture; JS/DOM/forms/link navigation verified. |
| PARITY-003 | Rust-first engine | PARTIAL | Servo is Rust-first but not a complete replacement for Gecko/Chromium/WebKit. |
| PARITY-004 | Vertical tabs | VERIFIED | compact resizable sidebar, favicons/titles, close-on-hover, active state, scrolling tab list and real switching; see `redesign-dark-normal.png`. |
| PARITY-005 | Tab reorder | PARTIAL | drag payload/reorder implemented; broader edge cases not exhaustively verified. |
| PARITY-006 | Pinned/essential tabs | PARTIAL | visually separated pinned/essential section with live pages verified; not all upstream behaviors replicated. |
| PARITY-007 | Tab groups | PARTIAL | state field exists; full visual grouping UX is incomplete. |
| PARITY-008 | Workspaces | VERIFIED | flattened active workspace row, bottom switcher/add control, drag tab to workspace and runtime per-workspace active-tab memory verified. |
| PARITY-009 | Workspace containers/profiles | NOT-STARTED | model has container field but no isolated container implementation. |
| PARITY-010 | Command palette/tab search | PARTIAL | opens centered palette, searches tabs/bookmarks/history and commands; focus recovery after close is verified. |
| PARITY-011 | Address autocomplete | PARTIAL | centered Ctrl+L suggestions match bookmarks/history/open tabs, deduplicate results and support ArrowUp/ArrowDown/Enter/Escape; no external suggest service. |
| PARITY-012 | Back/forward/reload/stop | VERIFIED | wired to Servo navigation; back/forward depends on engine session history correctness. |
| PARITY-013 | New/close/reopen tab | VERIFIED | shortcuts and sidebar controls; reopen uses serialized closed-tab stack. |
| PARITY-014 | Multi-window | PARTIAL | Ctrl+N/Ctrl+Shift+W spawns an independent process/window, verified in `docs/evidence/multiwindow-processes.png`; windows do not synchronize state. |
| PARITY-015 | Private browsing | PARTIAL | separate ephemeral process/profile verified in `docs/evidence/private-window.png`; root is removed after clean exit and private cookie isolation test passes. Persistent engine storage semantics remain limited. |
| PARITY-016 | Session restore | VERIFIED | restart and `kill -9` crash-restore manually verified. |
| PARITY-017 | Split view up to 4 live pages | VERIFIED | two/three/four live controlled/public panes with per-pane headers/layout controls verified; see `redesign-split.png`, `redesign-split-three-panes.png` and `redesign-grid-four-panes.png`. |
| PARITY-018 | Split resize | VERIFIED | horizontal/vertical dragging was already verified; grid column/row dragging is implemented and visually verified in `docs/evidence/grid-resize-drag.png`. |
| PARITY-019 | Glance | PARTIAL | modifier-click overlay opens a real page with dimmed backdrop and close/expand/split controls; source+target split verified in `redesign-glance-split.png`; lifecycle/edge cases incomplete. |
| PARITY-020 | Compact mode | PARTIAL | hidden sidebar and edge-hover overlay verified; behavior is simpler than upstream compact-mode customization. |
| PARITY-021 | Keyboard shortcuts | VERIFIED | core mappings documented in README/source; not full upstream set. |
| PARITY-022 | Native menus/context menus | PARTIAL | app menu and link context menu exist; full page/image/tab context menus incomplete. |
| PARITY-023 | Bookmarks | PARTIAL | toggle/list/search/export support; no rich folders/editing UX. |
| PARITY-024 | History | PARTIAL | shell history records completed navigations and panel/search. |
| PARITY-025 | Downloads | BLOCKED | menu row is visibly disabled/unsupported; no fake entries. Servo 0.9 lacks HTML download attribution/download manager API. |
| PARITY-026 | Find in page | PARTIAL | uses engine evaluation/`window.find`, count display; no full highlight navigation UX. |
| PARITY-027 | Zoom | PARTIAL | per-tab zoom forwarded to engine. |
| PARITY-028 | Fullscreen | PARTIAL | fullscreen event hides browser chrome; OS fullscreen transition/video behavior not complete. |
| PARITY-029 | Light/dark/system themes | PARTIAL | explicit graphite dark and light chrome verified; system mode observes host appearance, while platform integration remains limited. |
| PARITY-030 | Settings/profile UI | PARTIAL | settings panel, clear/export/reset permissions; no full profile manager. |
| PARITY-031 | Camera/mic/geolocation/notifications prompts | PARTIAL | permission mediation UI exists; geolocation/notification prompt verified. Device capture itself depends on Servo/platform support. |
| PARITY-032 | Per-site permissions | VERIFIED | allow/deny decisions persist in browser settings and can reset. |
| PARITY-033 | Cookie/storage isolation | PARTIAL | private memory-only storage passes; controlled persistent cookies/localStorage survive three clean restarts, remain isolated by profile/origin, and explicit clearing persists; broader storage/crash flush unclaimed (fab8d9c). |
| PARITY-034 | Certificate error page | BLOCKED | self-signed TLS fails closed and shows an engine-generated/unpolished page; see `docs/evidence/certificate-error.png`. |
| PARITY-035 | Clear browsing data | PARTIAL | shell data clear plus Servo memory/storage clear APIs; deletion guarantees not independently audited. |
| PARITY-036 | Import/export | PARTIAL | explicit export and limited import helpers; ready branch adds capped/sanitized import, preview API, private/unsafe export filtering and no default settings overwrite; no automatic personal-profile import or picker UI. |
| PARITY-037 | Accessibility/focus keyboard | PARTIAL | focus handles/keyboard shortcuts exist; platform accessibility tree missing. |
| PARITY-038 | HiDPI | PARTIAL | scale forwarded to renderer; only one Linux display environment verified. |
| PARITY-039 | Loading/error/empty states | PARTIAL | redesigned empty state and load failures visible; upstream-quality error pages are incomplete. |
| PARITY-040 | Favicons/titles | PARTIAL | titles verified; bounded engine-provided data PNG and SVG favicons render in tab rows when exposed, missing/unsupported favicons use neutral local fallback; no independent raw favicon network fetch. |
| PARITY-041 | Scrolling | VERIFIED | real page scrolling/input exercised. |
| PARITY-042 | Video/media | BLOCKED | control UI responded visually in manual test, but timestamp did not advance in one run; not claimed as working. |
| PARITY-043 | DevTools | NOT-STARTED | no verified embedding API integration. |
| PARITY-044 | Extensions | NOT-STARTED | no verified engine capability. |
| PARITY-045 | DRM | NOT-STARTED | intentionally no bypass; Servo does not provide mainstream DRM parity. |
| PARITY-046 | Automatic updates | NOT-STARTED | none. |
| PARITY-047 | macOS/Windows support | NOT-STARTED | no claim; only Linux/X11 session was exercised. |
