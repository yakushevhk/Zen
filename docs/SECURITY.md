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
| sandbox | `ZEN_ENABLE_SANDBOX=1` was retested against the controlled fixture. Servo produced a MemoryProfiler thread panic (`UnregisterReporter: system-content ... name is unknown`) and logged `wait() is not yet implemented for sandboxed processes`; sandbox therefore remains off by default and only opt-in experimental. Multiprocess isolation without a sandbox is not a strong security boundary. |
| web standards | Servo 0.9 is incomplete compared with Gecko/Chromium/WebKit. Missing or incorrect web platform behavior can itself have security/compatibility consequences. |
| persistent web storage | controlled cookies/localStorage now survive three clean process restarts in the regression fixture and explicit clearing persists, but broader storage types, crash-time flush behavior and deletion completeness are not independently guaranteed. |
| authentication | HTTP authentication delegate UI is not implemented. |
| downloads | Servo 0.9 does not implement HTML download attribution/expose a complete download-manager API; no download safety workflow can honestly be claimed. |
| DRM/media | no DRM support or bypass; media support is limited by Servo/GStreamer and codec availability. |
| extensions | no verified extension API. |
| accessibility | Servo exposes accessibility-related infrastructure, but it is not yet connected to a platform accessibility tree. |
| sandboxed file access | file picker rendering exists, but end-to-end file upload behavior is not fully verified. |
| update system | none. |

## Operational recommendations

- Test only non-sensitive local or public pages.
- Do not enter real passwords or personal data.
- Prefer the default secure certificate behavior; never add flags that globally ignore certificate errors.
- Assume the experimental multiprocess mode is not equivalent to Firefox/Chrome sandboxing.
- Treat permission persistence, storage deletion, media capture and private-mode guarantees as unproven until additional independent audits exist.
