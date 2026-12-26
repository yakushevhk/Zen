# Security model and limitations

This build is experimental. Do not use it for sensitive browsing, credentials, payments or hostile content.

## What is enforced

- Normal certificate validation is enabled: `ignore_certificate_errors` is never set by the application.
- Web content is rendered by Servo, not by trusted Rust/GPUI code.
- Privileged navigation schemes (`chrome:`, `moz-extension:`, `resource:`) are denied in the adapter, and `javascript:`/`vbscript:` typed into the address bar is normalized to `about:blank` rather than executed.
- Browser-native operations are only exposed through explicit embedder delegate events; arbitrary JavaScript cannot invoke filesystem or shell APIs.
- Permission requests are mediated by originating tab and stored per normalized origin (scheme/host/port) and feature with user-visible allow/deny/ask state. Servo 0.9 does not expose the exact iframe origin, so the prompt discloses that only the top-level origin is available.
- Private mode uses a unique owner-only temporary profile, memory-only Servo temporary storage, and does not load normal browser session state.
- There is no telemetry implementation and no code path intentionally sends URLs or credentials to a remote analytics endpoint.
- Download executables are not auto-opened; indeed Servo downloads are currently not implemented at all rather than being unsafe or fake.
- Destructive profile actions require an explicit confirmation. Browser-state deletions are scoped, bookmarks are not included unless selected, and Servo site-data deletion is reported as requested rather than completed because Servo exposes no completion callback.
- Export/import use GPUI/xdg-desktop-portal native file chooser requests. If the portal session bus is unavailable, the action fails visibly and no arbitrary fallback path is written or read.

## Known serious limitations

| Area | Current reality |
|---|---|
| sandbox | Re-probed at the fail-closed milestone: with `ZEN_ENABLE_SANDBOX=1` the content process does install a seccomp filter (`Seccomp_filters: 1` in `/proc/<pid>/status`), but the controlled loopback page never renders — the viewport stays blank and no load completion arrives. Earlier probes also produced a MemoryProfiler thread panic (`UnregisterReporter: system-content ... name is unknown`) and `wait() is not yet implemented for sandboxed processes` is logged at startup. Root cause is upstream: the Linux `content_process_sandbox_profile` in `servo-constellation` whitelists only `/dev/urandom` and bundled resources — no font paths, no fontconfig caches — and sandboxed-process lifecycle management is unimplemented. Fixing it requires patching non-vendored Servo crates, i.e. core engine work outside the allowed scope. Sandboxing therefore stays explicitly blocked/unavailable, not silently disabled: content is unsandboxed, and the browser enforces a fail-closed posture instead. Multiprocess isolation without a sandbox is not a strong security boundary. |
| fail-closed remote gate | Because content is unsandboxed, remote (non-loopback) network access is denied by default at two layers: (1) the engine `request_navigation` hook covers typed addresses and in-page link clicks; (2) the Servo `load_web_resource` interception hook covers every HTTP/HTTPS resource load — subresources (`<img>`, `<script>`, `<link>`), `fetch()`/XHR, and critically redirect hops, which never re-consult the navigation hook (verified: a loopback page redirecting to a remote host is blocked at the resource layer, not the navigation layer). Blocked remote loads are cancelled before any bytes leave the machine. **Verified gap:** WebSocket connections do not pass through `load_web_resource` in Servo 0.9 (`servo-net`'s `websocket_loader` has its own connect path), so a loopback page can still open a remote WebSocket — the posture is therefore a *fixture-only preview*, not a network sandbox. Loopback (`127.0.0.0/8`, `::1`, `localhost`) and non-network schemes load normally. Remote access requires the deliberate per-launch opt-in `ZEN_UNSAFE_ALLOW_REMOTE=1`, disclosed in a persistent chrome warning strip. `ZEN_ENABLE_SANDBOX`/`ZEN_DISABLE_SANDBOX` both set is a configuration error: engine startup is refused rather than guessed. Invalid TLS is never silently accepted: `ignore_certificate_errors` stays false and a self-signed loopback server fails to load its content in the regression test. |
| web standards | Servo 0.9 is incomplete compared with Gecko/Chromium/WebKit. Missing or incorrect web platform behavior can itself have security/compatibility consequences. |
| beforeunload on close | Servo surfaces `beforeunload` to the embedder for in-page navigations (regression-tested: deny keeps the document, allow navigates), but closing a tab does **not** raise a beforeunload request in Servo 0.9 — the pipeline is torn down without consult. Tab sleep/close therefore relies on the in-page safety probe (dirty forms, active media, contenteditable, iframes) plus explicit user confirmation for anything unsafe; a page whose only state protection is a `beforeunload` handler can still lose state when its tab is closed or slept. The deny-without-dialog path is implemented in the embedder and triggers the day the engine surfaces the request. |
| persistent web storage | controlled cookies/localStorage now survive three clean process restarts in the regression fixture and explicit clearing persists, but broader storage types, crash-time flush behavior and deletion completeness are not independently guaranteed. |
| authentication | HTTP authentication delegate UI is not implemented. |
| downloads | Servo 0.9 does not implement HTML download attribution/expose a complete download-manager API; no download safety workflow can honestly be claimed. |
| DRM/media | no DRM support or bypass; media support is limited by Servo/GStreamer and codec availability. |
| extensions | no verified extension API. |
| accessibility | Servo exposes accessibility-related infrastructure, but it is not yet connected to a platform accessibility tree. |
| sandboxed file access | file picker rendering exists, but end-to-end file upload behavior is not fully verified. |
| update system | none. |

## Platform support

Verified platform is **Linux x86_64 with X11** only. The following are explicitly deferred until actually implemented and verified — they are not claimed, even experimentally: macOS, Windows, Wayland, HiDPI/2x-scale correctness, full media/video playback, DRM, browser extensions, devtools, containers/multi-account containers, OS accessibility-tree integration, and automatic updates. The browser must not be presented as a full-parity replacement for any production browser.

## Operational recommendations

- Test only non-sensitive local or public pages.
- Do not enter real passwords or personal data.
- Prefer the default secure certificate behavior; never add flags that globally ignore certificate errors.
- Assume the experimental multiprocess mode is not equivalent to Firefox/Chrome sandboxing.
- Treat permission persistence, storage deletion, media capture and private-mode guarantees as unproven until additional independent audits exist.
