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

`vendor/servo-constellation` is an exact copy of the published `servo-constellation-0.9.0` crate plus narrow process-supervision corrections: content-process death detection in `process_manager.rs`/`constellation.rs` now attributes the exit to its script event loop and surfaces a crash to every webview with live pipelines on that loop (upstream treated every lifeline firing as a clean exit, so a killed or crashed renderer left a frozen tab indistinguishable from a live page); content-process spawn failures in `sandboxing.rs` propagate as errors and are reported to the embedder instead of either panicking the constellation thread (`spawn().expect`) or being silently dropped because the pipeline was never registered. The crate remains MPL-2.0 and the `[patch.crates-io]` entry makes the provenance explicit.
