# Security model and limitations

This build is experimental. Do not use it for sensitive browsing, credentials, payments or hostile content.

## What is enforced

- Normal certificate validation is enabled: `ignore_certificate_errors` is never set by the application.
- Web content is rendered by Servo, not by trusted Rust/GPUI code.
- Privileged navigation schemes (`chrome:`, `moz-extension:`, `resource:`) are denied in the adapter, and `javascript:`/`vbscript:` typed into the address bar is normalized to `about:blank` rather than executed.
- Browser-native operations are only exposed through explicit embedder delegate events; arbitrary JavaScript cannot invoke filesystem or shell APIs.
- Permission requests are mediated by originating tab and stored per normalized origin (scheme/host/port) and feature with user-visible allow/deny/ask state. Servo 0.9 does not expose the exact iframe origin, so the prompt discloses that only the top-level origin is available.
- Private mode uses a unique owner-only temporary profile, memory-only Servo temporary storage, and does not load normal browser session state.
- Regular same-profile multi-window use is single-writer: the first process owns the canonical session and shutdown marker; additional windows load only a startup snapshot, are visibly read-only for browser state, and use separate per-process engine scratch. Live cross-window synchronization is not claimed.
- Explicit `--context NAME` separate persistent profiles use independent process/profile roots and Servo runtimes; controlled loopback evidence verifies cookie/localStorage/memory-cache/browser-state separation, restart persistence, scoped deletion and private non-persistence. This is application-level separation only, not a security boundary against compromised unsandboxed content because all profiles run as the same OS user. This is not per-tab container isolation: all normal tabs inside one such window share that profile. The UI prototype is disabled from private windows so it cannot silently create persistent state there.
- Filesystem boundary: web content cannot navigate frames to `file:` URLs or load `file:` subresources unless the page itself is local; embedder-initiated `file:` loads (a user typing a file URL) stay allowed. Content-initiated `data:` top-level navigation is denied (content-spoofing vector blocked by reference browsers); `data:` subresources such as inline images are unaffected. Regression-tested both directions.
- There is no telemetry implementation and no code path intentionally sends URLs or credentials to a remote analytics endpoint.
- Downloaded files are never executed or auto-opened. Browser-renderable text documents can be saved only after an explicit confirmation; output stays inside the profile `downloads` directory, uses sanitized unique non-overwriting names, is size-capped and is written through a synced temporary file plus atomic unique-name reservation. Binary downloads and HTML download-attribute attribution remain unavailable because Servo 0.9 does not expose the required attribution/download-manager API.
- Destructive profile actions require an explicit confirmation. Browser-state deletions are scoped, bookmarks are not included unless selected, and Servo site-data deletion is reported as requested rather than completed because Servo exposes no completion callback.
- Export/import use GPUI/xdg-desktop-portal native file chooser requests. If the portal session bus is unavailable, the action fails visibly and no arbitrary fallback path is written or read.

## Process architecture (audited at source level)

- Content processes are spawned by re-executing the browser binary itself with `--content-process <ipc-token>`; the token bootstraps an `ipc-channel` (Unix-domain-socket) connection back to the constellation. Channel traffic is length-prefixed serialized Rust structures between same-user processes — there is no cross-machine attack surface, but also no authentication beyond same-UID filesystem permissions.
- Multiprocess isolation is on by default (`ZEN_DISABLE_MULTIPROCESS` opts out); the OS boundary between renderer and chrome is a plain process boundary, nothing stronger.
- Renderer death is now surfaced: the vendored constellation attributes an exited content process to its script event loop and reports a crash to every webview with live pipelines on it, then builds the standard replacement crash pipeline. A `kill -9` of a renderer is regression-tested to surface "This tab crashed" while the chrome stays alive; a clean tab close produces no crash report. Upstream Servo 0.9 treated every lifeline firing as a clean exit — a killed renderer left a frozen frame masquerading as a live page.
- Spawn failure is fail-visible: if the browser binary cannot be re-executed (removed or corrupted after launch), creating a tab reports a crash-class error to the user instead of panicking the constellation thread or hanging a blank tab forever. Verified by the missing-executable regression scenario.
- Linux SIGTERM/SIGINT/SIGHUP are bridged into the normal GPUI shutdown path with an eight-second forced-exit backstop. Content processes also carry the spawning parent PID and self-exit if reparented, bounding renderer lifetime after parent SIGKILL. This is process-lifetime hygiene only: it is not sandboxing, cannot save state after SIGKILL, and never signals a broad process group or unrelated process list.
- When `ZEN_ENABLE_SANDBOX=1` is requested, sandbox activation runs inside the content process at startup and a failure panics that process — content dies rather than silently running unsandboxed, so the navigation gate semantics are fail-closed even though the activation itself is unverified from the embedder side.

### Renderer crash containment (regression-tested)

Killing a content process (`kill -9`) is contained to the affected tab: the
browser chrome survives, the tab shows a native crash surface with the exact
exit status, and reload rebuilds the webview in a fresh content process
(verified end-to-end, see `scripts/crash_recovery_check.py` and
`docs/evidence/security-crash-recovery.png`). The vendored
`servo-constellation` deviation is deliberate: upstream Servo spawns an
in-content replacement crash pipeline synchronously from inside crash
handling; when that spawn fails, the error path re-enters the same handler
recursively until the constellation thread overflows its stack and the entire
browser aborts — turning a single-tab crash into a full browser crash. Zen
reports the crash to the embedder instead, which owns recovery. This trades
the in-content Servo crash page for a crash that cannot take down the browser.

## Known serious limitations

| Area | Current reality |
|---|---|
| sandbox | Re-probed at the isolation milestone: with `ZEN_ENABLE_SANDBOX=1` the content process dies during startup (MemoryProfiler thread panic in upstream `servo-profile`, `wait() is not yet implemented for sandboxed processes`). What changed at this milestone: the death is now surfaced — the tab shows a user-visible crash state with process-exit attribution instead of the previously documented silently blank viewport. Root cause remains upstream: the Linux `content_process_sandbox_profile` whitelists only `/dev/urandom` and bundled resources — no font paths, no fontconfig caches — and sandboxed-process lifecycle management is unimplemented. Sandboxing therefore stays explicitly experimental/unavailable, not silently disabled: content is unsandboxed by default, and the browser enforces the fail-closed posture instead. Multiprocess isolation without a sandbox is not a strong security boundary. Because activation failure kills the content process rather than falling back, a requested sandbox can never silently degrade into unsandboxed remote-capable content |
| fail-closed remote gate | Because content is unsandboxed, remote (non-loopback) network access is denied by default at two layers: (1) the engine `request_navigation` hook covers typed addresses and in-page link clicks; (2) the Servo `load_web_resource` interception hook covers every HTTP/HTTPS resource load — subresources (`<img>`, `<script>`, `<link>`), `fetch()`/XHR, and critically redirect hops, which never re-consult the navigation hook (verified: a loopback page redirecting to a remote host is blocked at the resource layer, not the navigation layer). Blocked remote loads are cancelled before any bytes leave the machine. **WebSocket coverage — re-verified at the flag-hardening milestone, correcting the earlier claim:** the RFC6455 opening handshake is an ordinary fetch with `RequestMode::WebSocket` in Servo 0.9 and therefore DOES pass through `load_web_resource` interception before any connection attempt; the earlier "websocket_loader bypasses the gate" note was an inference, not a measurement, and was wrong. Regression evidence (`servo_remote_websocket_is_denied_but_loopback_works`, hermetic: the non-loopback target is the machine's own primary address with a local probe server, no external traffic): a WebSocket to a non-loopback address produces a `ResourceBlocked` event, is cancelled before the handshake reaches the server, and fails in-page, while a loopback WebSocket genuinely opens. Worker-initiated WebSockets use the same `core_resource_thread` fetch path architecturally; WebSocket redirects cannot exist because the spec-mandated redirect mode is `error`. The residual honesty boundary: this verdict covers the ws/wss handshake interception point, not the post-upgrade byte stream (which is moot — without the handshake there is no stream), and the posture remains a fixture-only preview for all the other reasons in this document. Loopback (`127.0.0.0/8`, `::1`, `localhost`) and non-network schemes load normally. Remote access requires the deliberate per-launch opt-in `ZEN_UNSAFE_ALLOW_REMOTE=1`, disclosed in a persistent chrome warning strip. All security environment flags are strict tri-state since the hardening milestone: absent or any value other than exactly `1` means OFF — `ZEN_UNSAFE_ALLOW_REMOTE=0`, an empty value or junk previously enabled remote access through a mere presence check (regression-tested in `security_env_flag_parser_is_strict_tri_state`); invalid values are now treated as unset AND surfaced in the chrome warning strip. A requested OS sandbox is never treated as attested: there is no mechanism to independently verify seccomp actually confined the content process, so `sandbox_active` no longer participates in the network permission decision at all — remote access always requires the explicit unsafe opt-in, and the warning strip discloses the requested-vs-attested posture. `ZEN_ENABLE_SANDBOX`/`ZEN_DISABLE_SANDBOX` both set is a configuration error: engine startup is refused rather than guessed. Invalid TLS is never silently accepted: `ignore_certificate_errors` stays false and a self-signed loopback server fails to load its content in the regression test. |
| web standards | Servo 0.9 is incomplete compared with Gecko/Chromium/WebKit. Missing or incorrect web platform behavior can itself have security/compatibility consequences. |
| beforeunload on close | Servo surfaces `beforeunload` to the embedder for in-page navigations (regression-tested: deny keeps the document, allow navigates), but closing a tab does **not** raise a beforeunload request in Servo 0.9 — the pipeline is torn down without consult. Tab sleep/close therefore relies on the in-page safety probe (dirty forms, active media, contenteditable, iframes) plus explicit user confirmation for anything unsafe; a page whose only state protection is a `beforeunload` handler can still lose state when its tab is closed or slept. The deny-without-dialog path is implemented in the embedder and triggers the day the engine surfaces the request. |
| persistent web storage | controlled cookies/localStorage now survive three clean process restarts in the regression fixture and explicit clearing persists, but broader storage types, crash-time flush behavior and deletion completeness are not independently guaranteed. |
| authentication | HTTP authentication delegate UI is not implemented. |
| downloads | Explicitly consented text-document saves are implemented with path restriction, size cap, non-overwrite and no execution. Binary downloads and HTML download-attribute attribution are still blocked by Servo 0.9, so full download-manager parity is not claimed. |
| DRM/media | no DRM support or bypass; media support is limited by Servo/GStreamer and codec availability. |
| extensions | no verified extension API. |
| accessibility | Servo exposes accessibility-related infrastructure, but it is not yet connected to a platform accessibility tree. |
| sandboxed file access | file picker rendering exists, but end-to-end file upload behavior is not fully verified. |
| update system | none. |

## Platform support

Verified platform is **Linux x86_64 with X11** only. The following are explicitly deferred until actually implemented and verified — they are not claimed, even experimentally: macOS, Windows, Wayland, HiDPI/2x-scale correctness, full media/video playback, DRM, browser extensions, devtools, per-tab containers/multi-account containers, OS accessibility-tree integration, and automatic updates. The browser must not be presented as a full-parity replacement for any production browser.

## Operational recommendations

- Test only non-sensitive local or public pages.
- Do not enter real passwords or personal data.
- Prefer the default secure certificate behavior; never add flags that globally ignore certificate errors.
- Assume the experimental multiprocess mode is not equivalent to Firefox/Chrome sandboxing.
- Treat permission persistence, storage deletion, media capture and private-mode guarantees as unproven until additional independent audits exist.
