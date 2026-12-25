# Architecture

## Workspace crates

| Crate | Responsibility |
|---|---|
| `zen-browser` | executable entry point, process arguments, GPUI application/window setup, content-process entry |
| `zen-ui` | native GPUI/Ely browser chrome, input routing, overlays, panels, split/glance interaction, engine pumping |
| `zen-engine` | embeddable web-engine adapter, Servo lifecycle, webview delegates, offscreen frames, navigation/permission/control events |
| `zen-state` | serializable browser model: workspaces, tabs, bookmarks, history, settings, sessions, split groups |
| `zen-profiles` | persistent and ephemeral profile directories, session storage, import/export helpers, shutdown markers |
| `zen-platform` | platform-neutral shared utilities reserved for OS integration |
| `zen-tests` | controlled HTTP fixtures, engine integration tests and public WPT smoke subset |

The intentional boundary is `zen-engine`: GPUI never writes HTML/JS/TLS behavior itself, and web content cannot directly call native browser operations. Servo sends delegate events/navigation requests to the adapter; privileged schemes such as `chrome:`, `resource:` and extension schemes are denied.

## Rendering pipeline

1. `zen-engine` creates a Servo `WebView` for a browser tab.
2. Linux uses Servo multiprocess mode by default; the same executable handles `--content-process`.
3. Each webview renders through a `surfman` offscreen GL context.
4. Completed frames are read back in BGRA byte order when the GL implementation supports it. GPUI expects BGRA, so the image crate buffer is only a byte container and no separate red/blue swap pass is needed on that path; RGBA-only implementations still use a conversion fallback. The image is then uploaded to a GPUI `RenderImage` atlas entry.
5. The UI only copies frames marked dirty by the engine instead of cloning every cached frame every pump. Hidden live tabs are marked invisible in Servo and their rendering surfaces are reduced to 1×1 until they become visible again; visible panes are resized back to their real geometry in the same render pass.
6. Resize/scale events recreate or resize the underlying rendering surface and forward the physical size/scale to Servo.

This proves texture/surface lifetime, resize, multiple tabs and compositor output, but it is not a zero-copy production compositor path. CPU readback is a known performance cost.

## Tab lifecycle and hibernation

Tabs have explicit serialized lifecycle states: `loaded`, `background`, `suspended`, `restoring` and `crashed`. Restored background tabs are lazy by default. Automatic hibernation is an explicit user opt-in (`hibernate_inactive_tabs`, default off; old settings files migrate to off) because suspension discards page state. When enabled, a bounded policy keeps at most eight non-visible live background tabs (configurable in tests with `ZEN_MAX_LIVE_BACKGROUND_TABS` and `ZEN_HIBERNATE_INACTIVE`); least-recently-used live background tabs beyond that bound are evaluated for suspension. Visible split panes, pinned/essential tabs, loading/restoring/crashed tabs and tabs with mutated form state, media playback position, user-edited content or inaccessible/unknown iframe state are excluded.

The unsaved-state check is a best-effort in-page heuristic, not engine-verified dirty state. Servo 0.9 exposes no embedder API for form-mutation state, no way to query pending `beforeunload` handlers, and `WebViewDelegate::request_unload` only fires for document-initiated unloads rather than embedder-initiated close. The implemented heuristic therefore combines two signals, both delivered through public supported APIs: (1) a document-start tracker injected via `UserContentManager` (`zen_engine::DIRTY_TRACKER_SCRIPT`) that counts capture-phase `input`/`change` events in every frame window of the webview, and (2) a point-in-time DOM snapshot (`zen_ui::SUSPENSION_SAFETY_SCRIPT`) comparing form values against their default values, reading media playback positions and recursing into same-origin frames. Known limits: the tracker runs in the page realm so a hostile or broken page can tamper with it; programmatic `value` writes fire no events and are only caught by the snapshot; mutation after the final check but before close cannot be observed (hidden tabs receive no user input, so user typing cannot race, but script-driven mutation can); non-form application state such as canvas editors is undetectable. A genuine engine-level dirty bit would require new constellation IPC plus patches across the non-vendored servo/constellation/embedder-traits crates, which is out of scope. Suspension closes the Servo webview and releases its content process/frame/input/control state while preserving tab metadata and the captured scroll offset in memory. A suspension check can never close a tab once its result is stale: the verdict is discarded if the opt-in was turned off, the tab was activated or shown in a split (visibility epoch changed), or the tab navigated (URL changed) while the check was in flight. Turning the setting off does not reload already-suspended tabs; they stay asleep and reload only when selected. Restored background tabs are still lazy at startup regardless of the setting, because nothing live is destroyed — they never had a webview in the new session.

Selecting a suspended tab recreates the webview and reloads the URL. This is explicitly presented as a reload, not true session restoration: Servo 0.9 does not expose an API to serialize and restore a webview's full browsing session, so back/forward state and in-page JavaScript state are not preserved. Scroll position is reapplied after load on a best-effort basis. The moon icon marks sleeping tabs.

GPUI 0.3 images are CPU-backed atlas entries keyed by unique image IDs and Servo 0.9 embeds webviews through offscreen surfaces. Neither public API exposes a supported shared-GPU-texture path suitable for multiple independently clipped browser panes in one GPUI window, so the pipeline remains readback/upload rather than zero-copy. The implemented optimizations are direct BGRA readback where supported, dirty-frame-only presentation, hidden-surface reduction and hibernation; no zero-copy claim is made.

## Input and focus

GPUI pointer/keyboard events are translated into Servo input events. Text input is forwarded through Servo's IME/input methods. Embedder controls (`select`, color/file picker, dialogs, context menus) are represented as native GPUI overlays rather than HTML lookalikes inside the page. Controls carry exact ownership: unique id, owning tab and document generation; only the control instance actually rendered can be responded to, generation bumps on navigation invalidate stale queued dialogs, the detached file chooser validates its authorization token before submitting, and beforeunload requests reach a native Stay/Leave dialog rather than being auto-allowed.

A real upstream Servo 0.9 focus/blur bug closed `<select>` controls immediately. `vendor/servo-script` is an exact copy of the published `servo-script-0.9.0` crate plus narrow corrections in `dom/html/form_controls/htmlselectelement.rs` and favicon rasterization completion: the embedder control is hidden on the actual `blur` event rather than on non-blur focus events, and vector favicons are completed through the document that requested rasterization instead of being dropped by the layout-image completion path. The crate remains MPL-2.0 and the `[patch.crates-io]` entry makes the provenance explicit.

`vendor/servo-fonts` is an exact copy of the published `servo-fonts-0.9.0` crate, minus its large test-font fixtures, plus one narrow Linux fallback correction: `CJK Symbols and Punctuation` uses the same Noto CJK fallback families already used for nearby CJK blocks. This fixes script-neutral punctuation such as U+3002 when the host fontconfig installation provides those fonts; it does not bundle font binaries. The crate remains MPL-2.0 and the `[patch.crates-io]` entry makes the provenance explicit.

`vendor/servo-storage` is an exact copy of the published `servo-storage-0.9.0` crate plus two narrow storage corrections in `client_storage.rs`: persistent mode uses the supplied Servo `config_dir` for disk-backed client storage, while `temporary_storage` uses the crate's existing in-memory SQLite engine instead of creating disk-backed temporary client-storage directories. Zen also passes no Servo `config_dir` in temporary-storage mode, so cookies, HSTS/auth state and web storage are memory-only for private windows. The crate remains MPL-2.0 and the `[patch.crates-io]` entry makes the provenance explicit.

`vendor/servo-default-resources` is an exact copy of the published `servo-default-resources-0.9.0` crate with one narrow security change to `resources/badcert.html`: certificate failures render an explicit warning and do not offer a temporary certificate override in this experimental build. The crate remains MPL-2.0 and the `[patch.crates-io]` entry makes the provenance explicit.

`vendor/gpui` is the locally patched GPUI copy required by Ely's exact-revision patch chain. In addition to the upstream/Ely platform patches it carries a narrow tooltip race correction: pressing a hovered control now cancels its still-pending tooltip instead of allowing the tooltip to appear after the press and remain over the control's menu. This is chrome behavior only; it does not alter web engine behavior.

## Browser state and profiles

`BrowserState` is serializable and independent of Servo. Profiles store `session.json`, optional exported data and an engine directory. A clean-shutdown marker distinguishes normal restart from crash recovery. `Profile::private()` uses a temporary per-process directory and deletes it on drop; a private browser process does not load the normal session.

Persistent cookie/localStorage behavior is now covered by a multi-process integration regression: one write actor followed by three clean restart read actors preserves both values, separate profiles/origins remain isolated, and explicit site-data clearing survives another restart. This covers the controlled fixture path only; broader Servo storage types and crash-time flush guarantees are not claimed.

## Windows and process model

Servo 0.9 global options can be initialized only once per process. Consequently “new window” spawns another browser executable process. Windows are independent and do not synchronize browser state yet. This is an explicit architectural workaround, not shared multi-window state.

Linux process isolation is enabled through Servo multiprocess mode. Sandbox mode exists behind `ZEN_ENABLE_SANDBOX=1` but observed child-process failures make it experimental and disabled by default.

## Split view and glance

A split group contains two to four real tab IDs, one layout and resize ratios. Horizontal/vertical groups have draggable dividers and persist adjusted ratios. Grid layout positions up to four live pages; cell weights drive row/column sizes and adjacent row/column divider drags adjust pairs while preserving their sum.

Glance is implemented as an overlay backed by a real additional engine tab. The configured modifier click marks the next link navigation as a glance request (expiring after 1200 ms, so late navigations are not misattributed); the adapter denies the in-place navigation and opens the target in the overlay instead. A single owner teardown path covers replacement, close button, Escape, opener close or navigation, workspace switch, promote and split, so the ephemeral engine tab and its caches cannot be orphaned; URL changes inside the overlay are tracked so promote/split open the actual post-redirect page in a new tab without clobbering the opener, and the ephemeral view is resized when the window size changes.

Find in page evaluates a small script in the active tab. Servo 0.9 has no `window.find`, so match stepping is implemented with a real TreeWalker/Range/Selection flow evaluated in the page: the selection object genuinely changes and the match is scrolled into view, while highlight painting depends on Servo's selection rendering. Results carry a per-query generation and the originating tab; the pump discards late responses whose generation or tab no longer matches, and tab activation/close/navigation invalidates state, with the open query re-run against the newly active tab. Because Ely input events do not carry modifiers, Shift+Enter backward stepping is unavailable; Enter steps forward and the previous/next buttons use the same mechanism.

## Data management

Bookmarks/history/settings/session are implemented in `zen-state`. Clear-data controls clear browser-shell data and call Servo's storage/cache clear APIs where exposed. Export is explicit and writes JSON/HTML only when requested. There is no automatic reader of other browsers' personal profiles.

## Explicitly not implemented internally

- no custom HTML parser, JS engine or TLS stack
- no DRM bypass
- no extension execution layer
- no fake download entries
- no hidden telemetry
## Tab groups

Tab groups are explicit workspace-scoped entities (`zen-state/src/groups.rs`): stable UUIDs, name, collapsed flag. They never close pages — `ungroup` only dissolves membership. Pinned/essential tabs are excluded because they live in the separate pinned section; moving a tab across workspaces drops membership; close/undo preserves membership while the group entity exists, and `normalize_tab_groups` drops dangling refs, cross-workspace membership, duplicate IDs and groups in unknown workspaces. Sessions written before groups existed migrate to an empty list. Selecting or splitting a collapsed member always expands its group, and rendering never hides the active or a split-visible member even in a collapsed group. Creation/rename/removal run through the native command palette (`group [new] <name>`, `group rename <name>`, `group remove`, `ungroup`), drag-and-drop onto a group header also assigns, and a palette `group new` name matching an existing workspace group reuses it. Group metadata is session state only: export files never contain groups, so private group names cannot leak through export.

## Fail-closed security posture

Servo's Linux sandbox is unavailable (see docs/SECURITY.md: seccomp filter installs but rendering never completes, profile lacks font paths, sandboxed-process `wait()` is unimplemented), so web content runs unsandboxed and the browser compensates with a fail-closed navigation gate rather than pretending safety. The policy lives in the engine: `SharedEngineState::navigation_permitted` allows loopback (`127.0.0.0/8`, `::1`, `localhost`) and non-network schemes always, and everything remote only when the sandbox is active or the deliberate per-launch opt-in `ZEN_UNSAFE_ALLOW_REMOTE=1` is present. It is enforced twice: in the `request_navigation` delegate hook (covers in-page link clicks, redirects and iframe navigations) and in embedder-initiated `navigate`/`create_tab` paths, which bypass the constellation hook. Denied navigations emit `NavigationBlocked` and the UI renders a native error page; no network request is ever issued. `ZEN_ENABLE_SANDBOX`+`ZEN_DISABLE_SANDBOX` together is a configuration error and engine startup is refused. A persistent chrome warning strip discloses the unsandboxed posture in both modes. There is no silent fallback in the sandbox attempt itself: Servo panics inside the content process if activation fails.

