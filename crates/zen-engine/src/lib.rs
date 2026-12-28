//! Servo-backed engine adapter. This crate is the only place that knows Servo types.

mod rendering;

use std::cell::RefCell;
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use anyhow::{Context as AnyhowContext, Result, anyhow};
use dpi::PhysicalSize;
use futures::channel::mpsc::UnboundedSender;
use image::RgbaImage;
use servo::user_contents::UserStyleSheet;
use servo::{
    AllowOrDenyRequest, CreateNewWebViewRequest, EmbedderControl, EventLoopWaker, InputEvent,
    JSValue, JavaScriptEvaluationError, LoadStatus, NavigationRequest, Opts, PermissionRequest,
    Preferences, RenderingContext, Scroll, Servo, ServoBuilder, Theme, UserContentManager,
    UserScript, WebView, WebViewBuilder, WebViewDelegate, WebViewPoint,
};
use surfman::Error as SurfmanError;
use url::Url;
use zen_state::TabId;

pub use rendering::{RenderBackend, ZenRefreshDriver, ZenRenderingContext};
pub use servo;

/// Property name shared with the suspension inspector in zen-ui. Both names must stay in sync.
pub const MUTATION_COUNTER_PROPERTY: &str = "__zenMutationEvents";

/// Document-start tracker injected through Servo's supported `UserContentManager` API.
/// It records `input`/`change` events per frame window so the hibernation check can
/// tell observed mutation events apart from a static DOM snapshot. This is an in-page
/// heuristic: it runs in the page realm, so a hostile or broken page can tamper with it,
/// and programmatic `value` writes that fire no events are only covered by the separate
/// snapshot comparison.
pub const DIRTY_TRACKER_SCRIPT: &str = r#"(() => {
  if (window.__zenDirtyTrackerInstalled) return;
  window.__zenDirtyTrackerInstalled = true;
  window.__zenMutationEvents = 0;
  const record = () => {
    window.__zenMutationEvents = (window.__zenMutationEvents || 0) + 1;
  };
  window.addEventListener('input', record, true);
  window.addEventListener('change', record, true);
})()"#;

/// User-origin canvas fallback for Servo 0.9's incorrect light default canvas on
/// unstyled dark documents. Author styles have precedence over user stylesheets.
pub const DARK_CANVAS_FALLBACK_STYLESHEET: &str = r#"@media (prefers-color-scheme: dark) {
  html, body { background-color: #1c1b22; }
}"#;

#[derive(Clone, Debug)]
pub struct EngineConfig {
    pub config_dir: PathBuf,
    pub temporary_storage: bool,
    pub multiprocess: bool,
    pub sandbox: bool,
    /// Deliberate per-launch opt-in: allow remote (non-loopback) navigation even though
    /// content processes are not sandboxed. Has no effect when `sandbox` is active.
    pub allow_remote_unsandboxed: bool,
    pub devtools: bool,
    pub user_agent: Option<String>,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            config_dir: PathBuf::from("zen-engine-profile"),
            temporary_storage: false,
            multiprocess: true,
            sandbox: false,
            allow_remote_unsandboxed: false,
            devtools: false,
            user_agent: Some(format!("ZenRust/0.1 Servo/0.9 ({})", std::env::consts::OS)),
        }
    }
}

#[derive(Clone, Debug)]
pub enum EngineEvent {
    UrlChanged {
        tab: TabId,
        url: String,
    },
    TitleChanged {
        tab: TabId,
        title: Option<String>,
    },
    StatusChanged {
        tab: TabId,
        status: Option<String>,
    },
    LoadChanged {
        tab: TabId,
        status: EngineLoadStatus,
    },
    HistoryChanged {
        tab: TabId,
        entries: Vec<String>,
        current: usize,
    },
    FrameReady {
        tab: TabId,
    },
    AnimatingChanged {
        tab: TabId,
        animating: bool,
    },
    Closed {
        tab: TabId,
    },
    Crashed {
        tab: TabId,
        reason: String,
    },
    FaviconChanged {
        tab: TabId,
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
    UnloadRequested {
        tab: TabId,
    },
    PermissionRequested {
        tab: TabId,
        feature: String,
    },
    EmbedderControlShown {
        tab: TabId,
        description: String,
    },
    EmbedderControlHidden {
        tab: TabId,
        control: servo::EmbedderControlId,
    },
    NavigationRequested {
        tab: TabId,
        url: String,
    },
    NavigationBlocked {
        tab: TabId,
        url: String,
    },
    ResourceBlocked {
        tab: TabId,
        url: String,
        main_frame: bool,
    },
    ConsoleMessage {
        tab: TabId,
        level: String,
        message: String,
    },
    NotificationShown {
        tab: TabId,
        title: String,
        body: String,
    },
    FullscreenChanged {
        tab: TabId,
        fullscreen: bool,
    },
    GlanceRequested {
        tab: TabId,
        url: String,
    },
    NewViewRequested {
        parent: TabId,
    },
    NewViewCreated {
        parent: TabId,
        tab: TabId,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineLoadStatus {
    Started,
    HeadParsed,
    Complete,
    Stopped,
}

impl From<LoadStatus> for EngineLoadStatus {
    fn from(value: LoadStatus) -> Self {
        match value {
            LoadStatus::Started => Self::Started,
            LoadStatus::HeadParsed => Self::HeadParsed,
            LoadStatus::Complete => Self::Complete,
            LoadStatus::Stopped => Self::Stopped,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct RenderPerfStats {
    pub frames: u64,
    pub paint_us: u64,
    pub readback_us: u64,
    pub present_us: u64,
    pub pixels: u64,
    pub direct_bgra_frames: u64,
}

impl RenderPerfStats {
    fn add(
        &mut self,
        paint: Duration,
        readback: Duration,
        present: Duration,
        pixels: usize,
        direct_bgra: bool,
    ) {
        self.frames += 1;
        if direct_bgra {
            self.direct_bgra_frames += 1;
        }
        self.paint_us += paint.as_micros() as u64;
        self.readback_us += readback.as_micros() as u64;
        self.present_us += present.as_micros() as u64;
        self.pixels += pixels as u64;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GlancePendingMode {
    Explicit,
    PinnedLink,
}

#[derive(Default)]
pub struct SharedEngineState {
    events: RefCell<VecDeque<EngineEvent>>,
    frames: RefCell<HashMap<TabId, RgbaImage>>,
    dirty_frames: RefCell<HashSet<TabId>>,
    paint_requests: RefCell<HashSet<TabId>>,
    frame_timestamps: RefCell<HashMap<TabId, Vec<Instant>>>,
    backends: RefCell<HashMap<TabId, RenderBackend>>,
    pending_new_views: RefCell<Vec<(TabId, CreateNewWebViewRequest)>>,
    embedder_controls: RefCell<HashMap<TabId, Vec<EmbedderControl>>>,
    permission_requests: RefCell<VecDeque<(TabId, String, String, PermissionRequest)>>,
    dark_theme: std::cell::Cell<bool>,
    unload_requests: RefCell<VecDeque<(TabId, AllowOrDenyRequest)>>,
    glance_pending: RefCell<Option<(TabId, Instant, GlancePendingMode)>>,
    render_perf: RefCell<RenderPerfStats>,
    allow_remote_unsandboxed: std::cell::Cell<bool>,
}

/// Strictly parsed security environment flags. Every flag is tri-state:
/// absent means off, exactly `1` means on, and ANY other value — including
/// `0`, the empty string, `true` or junk — is invalid: treated as off
/// (fail-closed) and reported for a visible startup warning. This closes the
/// presence-check hole where `ZEN_UNSAFE_ALLOW_REMOTE=0` or an empty value
/// enabled remote access.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SecurityEnvFlags {
    pub allow_remote_unsandboxed: bool,
    pub sandbox_requested: bool,
    pub sandbox_disabled: bool,
    /// Human-readable descriptions of every invalid value, for the UI warning.
    pub invalid: Vec<String>,
}

impl SecurityEnvFlags {
    pub fn contradictory_sandbox_flags(&self) -> bool {
        self.sandbox_requested && self.sandbox_disabled
    }
}

pub fn parse_security_env(get: impl Fn(&str) -> Option<String>) -> SecurityEnvFlags {
    fn tristate(
        get: &impl Fn(&str) -> Option<String>,
        name: &str,
        invalid: &mut Vec<String>,
    ) -> bool {
        match get(name) {
            None => false,
            Some(value) if value == "1" => true,
            Some(value) => {
                invalid.push(format!(
                    "{name}={value:?} ignored: only exactly '1' enables it; treated as unset"
                ));
                false
            }
        }
    }
    let mut invalid = Vec::new();
    SecurityEnvFlags {
        allow_remote_unsandboxed: tristate(&get, "ZEN_UNSAFE_ALLOW_REMOTE", &mut invalid),
        sandbox_requested: tristate(&get, "ZEN_ENABLE_SANDBOX", &mut invalid),
        sandbox_disabled: tristate(&get, "ZEN_DISABLE_SANDBOX", &mut invalid),
        invalid,
    }
}

pub fn parse_security_env_from_process() -> SecurityEnvFlags {
    parse_security_env(|name| std::env::var(name).ok())
}

/// True when a URL must stay inside the fail-closed local posture: loopback or
/// non-network schemes only. Remote http/https/ws/wss requires the explicit
/// per-launch unsafe opt-in. A malformed URL parses to nothing servo's network
/// stack can dial — it can never produce network traffic — so treating it as
/// local is not a network boundary hole; unknown non-network schemes (file:,
/// data:, about:) are confined separately by the filesystem/protocol boundary.
pub fn is_loopback_or_local_scheme(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return true;
    };
    match parsed.scheme() {
        "http" | "https" | "ws" | "wss" => parsed
            .host()
            .map(|host| match host {
                url::Host::Ipv4(ip) => ip.is_loopback(),
                url::Host::Ipv6(ip) => ip.is_loopback(),
                url::Host::Domain(domain) => domain.eq_ignore_ascii_case("localhost"),
            })
            .unwrap_or(false),
        _ => true,
    }
}

/// Filesystem boundary: web content must never navigate to or load `file:`
/// resources — only a page that is itself local (`file:`) may reference other
/// local files. Embedder-initiated `file:` loads (the user typing a file URL)
/// do not pass through the content navigation hook and stay allowed.
pub fn file_url_permitted_for_page(target_scheme: &str, page_is_file: bool) -> bool {
    target_scheme != "file" || page_is_file
}

/// Reference-browser protocol boundary: web content must not navigate a frame
/// to `data:` URLs (a phishing and content-spoofing vector blocked by Chrome
/// and Firefox). Embedder-initiated `data:` loads do not pass through the
/// content navigation hook and stay allowed; `data:` subresources (images,
/// favicons, media) are unaffected because this applies only to navigation.
pub fn data_url_navigation_permitted(target_scheme: &str) -> bool {
    target_scheme != "data"
}

impl SharedEngineState {
    fn navigation_permitted(&self, url: &str) -> bool {
        // No unverified sandbox bypass: a requested OS sandbox is never treated
        // as attested, because there is no mechanism to independently verify
        // that seccomp/gaol actually confined the content process. Remote
        // network access therefore always requires the explicit per-launch
        // unsafe opt-in.
        self.allow_remote_unsandboxed.get() || is_loopback_or_local_scheme(url)
    }
}

impl SharedEngineState {
    fn push(&self, event: EngineEvent) {
        self.events.borrow_mut().push_back(event);
    }

    fn request_paint(&self, tab: TabId) {
        self.paint_requests.borrow_mut().insert(tab);
    }

    fn drain_paint_requests(&self) -> Vec<TabId> {
        self.paint_requests.borrow_mut().drain().collect()
    }

    pub fn drain_events(&self) -> Vec<EngineEvent> {
        self.events.borrow_mut().drain(..).collect()
    }

    pub fn frame(&self, tab: TabId) -> Option<RgbaImage> {
        self.frames.borrow().get(&tab).cloned()
    }

    pub fn take_frame(&self, tab: TabId) -> Option<RgbaImage> {
        if !self.dirty_frames.borrow_mut().remove(&tab) {
            return None;
        }
        self.frames.borrow().get(&tab).cloned()
    }

    pub fn drain_dirty_frames(&self) -> Vec<(TabId, RgbaImage)> {
        let dirty: Vec<TabId> = self.dirty_frames.borrow_mut().drain().collect();
        dirty
            .into_iter()
            .filter_map(|tab| {
                self.frames
                    .borrow()
                    .get(&tab)
                    .cloned()
                    .map(|frame| (tab, frame))
            })
            .collect()
    }

    pub fn take_render_perf_stats(&self) -> RenderPerfStats {
        std::mem::take(&mut *self.render_perf.borrow_mut())
    }

    pub fn take_frame_timestamps(&self, tab: TabId) -> Vec<Instant> {
        let mut timestamps = self.frame_timestamps.borrow_mut();
        std::mem::take(timestamps.entry(tab).or_default())
    }

    pub fn backend(&self, tab: TabId) -> Option<RenderBackend> {
        self.backends.borrow().get(&tab).copied()
    }

    pub fn control_count(&self, tab: TabId) -> usize {
        self.embedder_controls
            .borrow()
            .get(&tab)
            .map_or(0, Vec::len)
    }

    pub fn drain_controls(&self) -> Vec<(TabId, EmbedderControl)> {
        let mut drained = Vec::new();
        for (tab, controls) in self.embedder_controls.borrow_mut().iter_mut() {
            drained.extend(controls.drain(..).map(|control| (*tab, control)));
        }
        drained
    }

    pub fn set_glance_pending(&self, tab: TabId) {
        *self.glance_pending.borrow_mut() =
            Some((tab, Instant::now(), GlancePendingMode::Explicit));
    }

    pub fn set_auto_glance_pending(&self, tab: TabId) {
        *self.glance_pending.borrow_mut() =
            Some((tab, Instant::now(), GlancePendingMode::PinnedLink));
    }

    pub fn clear_glance_pending(&self, tab: TabId) {
        if self
            .glance_pending
            .borrow()
            .is_some_and(|(pending, _, _)| pending == tab)
        {
            *self.glance_pending.borrow_mut() = None;
        }
    }

    fn consume_glance_pending(&self, tab: TabId, target: &Url, current: Option<&Url>) -> bool {
        let pending = *self.glance_pending.borrow();
        let Some((pending_tab, when, mode)) = pending else {
            return false;
        };
        if pending_tab != tab {
            return false;
        }
        *self.glance_pending.borrow_mut() = None;
        if when.elapsed() >= Duration::from_millis(1200) {
            return false;
        }
        match mode {
            GlancePendingMode::Explicit => true,
            GlancePendingMode::PinnedLink => {
                let target_origin = origin_string(target);
                let current_origin = current.and_then(origin_string);
                target_origin.is_some() && target_origin != current_origin
            }
        }
    }

    pub fn take_permission_request(&self) -> Option<(TabId, String, String, PermissionRequest)> {
        self.permission_requests.borrow_mut().pop_front()
    }

    pub fn deny_permission_requests_for_tab(&self, tab: TabId) {
        let requests = std::mem::take(&mut *self.permission_requests.borrow_mut());
        for (request_tab, feature, origin, request) in requests {
            if request_tab == tab {
                request.deny();
            } else {
                self.permission_requests.borrow_mut().push_back((
                    request_tab,
                    feature,
                    origin,
                    request,
                ));
            }
        }
    }

    pub fn take_unload_request(&self) -> Option<(TabId, AllowOrDenyRequest)> {
        self.unload_requests.borrow_mut().pop_front()
    }

    /// Returns a request to the front of the queue when the embedder cannot
    /// present it yet (another unload dialog is busy); it must be answered
    /// later rather than dropped unanswered.
    pub fn requeue_unload_request(&self, tab: TabId, request: AllowOrDenyRequest) {
        self.unload_requests.borrow_mut().push_front((tab, request));
    }

    /// Resolves any pending beforeunload requests for a closing tab with Allow:
    /// the user's explicit close is the leave decision, and an unanswered request
    /// would otherwise block the teardown indefinitely.
    pub fn allow_unload_requests_for_tab(&self, tab: TabId) {
        let requests = std::mem::take(&mut *self.unload_requests.borrow_mut());
        for (request_tab, request) in requests {
            if request_tab == tab {
                request.allow();
            } else {
                self.unload_requests
                    .borrow_mut()
                    .push_back((request_tab, request));
            }
        }
    }
}

#[derive(Clone)]
pub struct ZenEventLoopWaker {
    sender: UnboundedSender<()>,
}

impl ZenEventLoopWaker {
    pub fn new(sender: UnboundedSender<()>) -> Self {
        Self { sender }
    }
}

impl EventLoopWaker for ZenEventLoopWaker {
    fn clone_box(&self) -> Box<dyn EventLoopWaker> {
        Box::new(self.clone())
    }

    fn wake(&self) {
        let _ = self.sender.unbounded_send(());
    }
}

pub struct EngineTab {
    pub id: TabId,
    pub webview: WebView,
    pub rendering_context: Rc<ZenRenderingContext>,
}

fn push_bounded<T>(items: &mut Vec<T>, item: T, capacity: usize) {
    items.push(item);
    if items.len() > capacity {
        let excess = items.len() - capacity;
        items.drain(..excess);
    }
}

const MAX_FAVICON_DIMENSION: u32 = 512;
const MAX_FAVICON_RGBA_BYTES: usize = 1024 * 1024;

pub fn valid_favicon_rgba(width: u32, height: u32, rgba_len: usize) -> bool {
    width > 0
        && height > 0
        && width <= MAX_FAVICON_DIMENSION
        && height <= MAX_FAVICON_DIMENSION
        && rgba_len == width as usize * height as usize * 4
        && rgba_len <= MAX_FAVICON_RGBA_BYTES
}

fn convert_favicon_rgba(
    width: u32,
    height: u32,
    format: servo::PixelFormat,
    data: &[u8],
) -> Option<Vec<u8>> {
    let channels = match format {
        servo::PixelFormat::RGBA8 | servo::PixelFormat::BGRA8 => 4,
        servo::PixelFormat::RGB8 => 3,
        servo::PixelFormat::K8 => 1,
        servo::PixelFormat::KA8 => 2,
    };
    let expected = width as usize * height as usize * channels;
    if data.len() != expected || expected > MAX_FAVICON_RGBA_BYTES {
        return None;
    }
    let mut rgba = Vec::with_capacity(width as usize * height as usize * 4);
    match format {
        servo::PixelFormat::RGBA8 => rgba.extend_from_slice(data),
        servo::PixelFormat::BGRA8 => {
            for px in data.as_chunks::<4>().0 {
                rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
            }
        }
        servo::PixelFormat::RGB8 => {
            for px in data.as_chunks::<3>().0 {
                rgba.extend_from_slice(&[px[0], px[1], px[2], 255]);
            }
        }
        servo::PixelFormat::K8 => {
            for px in data {
                rgba.extend_from_slice(&[*px, *px, *px, 255]);
            }
        }
        servo::PixelFormat::KA8 => {
            for px in data.as_chunks::<2>().0 {
                rgba.extend_from_slice(&[px[0], px[0], px[0], px[1]]);
            }
        }
    }
    valid_favicon_rgba(width, height, rgba.len()).then_some(rgba)
}

pub fn origin_string(url: &Url) -> Option<String> {
    let host = url.host_str()?;
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let port = url.port_or_known_default()?;
    Some(format!("{}://{host}:{port}", url.scheme()))
}

pub fn normalized_origin(url: &str) -> Option<String> {
    Url::parse(url).ok().as_ref().and_then(origin_string)
}

fn servo_config_dir(config: &EngineConfig) -> Option<PathBuf> {
    (!config.temporary_storage).then(|| config.config_dir.clone())
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct EngineMemoryStats {
    pub tabs: usize,
    pub frames: usize,
    pub dirty_frames: usize,
    pub paint_requests: usize,
    pub frame_timestamp_entries: usize,
    pub frame_timestamps: usize,
    pub permission_requests: usize,
    pub embedder_controls: usize,
    pub backends: usize,
    pub pending_new_views: usize,
}

pub struct EngineRuntime {
    servo: Servo,
    shared: Rc<SharedEngineState>,
    tabs: HashMap<TabId, EngineTab>,
    config: EngineConfig,
    last_frame_start_count: usize,
    user_content_manager: Rc<UserContentManager>,
}

impl EngineRuntime {
    pub fn new(config: EngineConfig, wake_sender: UnboundedSender<()>) -> Result<Self> {
        // A second browser window shares the process-global provider; repeated installation is expected.
        let _ = rustls::crypto::aws_lc_rs::default_provider().install_default();

        let opts = Opts {
            config_dir: servo_config_dir(&config),
            temporary_storage: config.temporary_storage,
            multiprocess: config.multiprocess,
            sandbox: config.sandbox,
            ignore_certificate_errors: false,
            hard_fail: false,
            ..Default::default()
        };

        let mut preferences = Preferences {
            network_http_proxy_uri: String::new(),
            network_https_proxy_uri: String::new(),
            ..Default::default()
        };
        if let Some(user_agent) = &config.user_agent {
            preferences.user_agent = user_agent.clone();
        }
        preferences.dom_webgpu_enabled = true;
        preferences.dom_crypto_subtle_enabled = true;
        preferences.dom_async_clipboard_enabled = true;
        preferences.dom_geolocation_enabled = true;
        preferences.dom_notification_enabled = true;
        preferences.media_testing_enabled = false;
        preferences.devtools_server_enabled = config.devtools;

        let servo = ServoBuilder::default()
            .opts(opts)
            .preferences(preferences)
            .event_loop_waker(Box::new(ZenEventLoopWaker::new(wake_sender)))
            .build();
        let user_content_manager = Rc::new(UserContentManager::new(&servo));
        user_content_manager
            .add_script(Rc::new(UserScript::new(DIRTY_TRACKER_SCRIPT.into(), None)));
        user_content_manager.add_stylesheet(Rc::new(UserStyleSheet::new(
            DARK_CANVAS_FALLBACK_STYLESHEET.into(),
            Url::parse("about:zen-dark-canvas").expect("valid user stylesheet URL"),
        )));
        Ok(Self {
            servo,
            shared: {
                let shared = SharedEngineState::default();
                shared
                    .allow_remote_unsandboxed
                    .set(config.allow_remote_unsandboxed);
                Rc::new(shared)
            },
            tabs: HashMap::new(),
            config,
            last_frame_start_count: ZenRefreshDriver::shared().frame_starts(),
            user_content_manager,
        })
    }

    pub fn shared(&self) -> Rc<SharedEngineState> {
        self.shared.clone()
    }

    pub fn config(&self) -> &EngineConfig {
        &self.config
    }

    pub fn spin(&mut self) {
        self.servo.spin_event_loop();
        self.process_pending_new_views();

        let frame_start_count = ZenRefreshDriver::shared().frame_starts();
        let frame_started = frame_start_count != self.last_frame_start_count;
        self.last_frame_start_count = frame_start_count;

        let mut paint_tabs = HashSet::new();
        for tab in self.shared.drain_paint_requests() {
            let animating = self
                .tabs
                .get(&tab)
                .is_some_and(|tab| tab.webview.animating());
            if animating && !frame_started {
                self.shared.request_paint(tab);
            } else {
                paint_tabs.insert(tab);
            }
        }
        if frame_started {
            for (id, tab) in &self.tabs {
                if tab.webview.animating() {
                    paint_tabs.insert(*id);
                }
            }
        }
        for tab in paint_tabs {
            self.paint_and_capture(tab);
        }
    }

    fn paint_and_capture(&mut self, id: TabId) {
        let Some(tab) = self.tabs.get(&id) else {
            return;
        };
        let paint_start = Instant::now();
        tab.webview.paint();
        let paint_elapsed = paint_start.elapsed();
        let size = tab.rendering_context.size();
        let rect = servo::DeviceIntRect::new(
            servo::DeviceIntPoint::new(0, 0),
            servo::DeviceIntPoint::new(size.width as i32, size.height as i32),
        );
        let readback_start = Instant::now();
        let image = tab.rendering_context.read_to_bgra_image(rect);
        let readback_elapsed = readback_start.elapsed();
        let pixels = image
            .as_ref()
            .map_or(0, |image| image.width() as usize * image.height() as usize);
        if let Some(image) = image {
            self.shared.frames.borrow_mut().insert(id, image);
            self.shared.dirty_frames.borrow_mut().insert(id);
        }
        let present_start = Instant::now();
        tab.rendering_context.present();
        let present_elapsed = present_start.elapsed();
        self.shared.render_perf.borrow_mut().add(
            paint_elapsed,
            readback_elapsed,
            present_elapsed,
            pixels,
            tab.rendering_context.last_readback_direct_bgra(),
        );
        let mut timestamps = self.shared.frame_timestamps.borrow_mut();
        let timestamps = timestamps.entry(id).or_default();
        push_bounded(timestamps, Instant::now(), 256);
    }

    pub fn create_tab(
        &mut self,
        id: TabId,
        url: &str,
        size: PhysicalSize<u32>,
        scale: f32,
    ) -> Result<()> {
        let url = Url::parse(url).with_context(|| format!("parsing URL {url}"))?;
        if !self.shared.navigation_permitted(url.as_str()) {
            log::warn!(
                "fail-closed: denied initial load of {url} (no active sandbox; set ZEN_UNSAFE_ALLOW_REMOTE=1 to override)"
            );
            self.shared.push(EngineEvent::NavigationBlocked {
                tab: id,
                url: url.to_string(),
            });
            let blank = Url::parse("about:blank").expect("about:blank parses");
            return self.create_tab_url(id, blank, size, scale, None);
        }
        self.create_tab_url(id, url, size, scale, None)
    }

    fn create_tab_url(
        &mut self,
        id: TabId,
        url: Url,
        size: PhysicalSize<u32>,
        scale: f32,
        request: Option<CreateNewWebViewRequest>,
    ) -> Result<()> {
        let rendering = Rc::new(ZenRenderingContext::new(size).map_err(render_error)?);
        rendering.make_current().map_err(render_error)?;
        self.shared
            .backends
            .borrow_mut()
            .insert(id, rendering.backend());
        let delegate = Rc::new(ZenWebViewDelegate {
            tab: id,
            shared: self.shared.clone(),
        });
        let rendering_trait: Rc<dyn RenderingContext> = rendering.clone();
        let builder = if let Some(request) = request {
            request.builder(rendering_trait)
        } else {
            WebViewBuilder::new(&self.servo, rendering_trait).url(url)
        };
        let webview = builder
            .delegate(delegate)
            .user_content_manager(self.user_content_manager.clone())
            .hidpi_scale_factor(euclid::Scale::new(scale))
            .build();
        webview.notify_theme_change(if self.shared.dark_theme.get() {
            Theme::Dark
        } else {
            Theme::Light
        });
        webview.resize(size);
        webview.show();
        self.tabs.insert(
            id,
            EngineTab {
                id,
                webview,
                rendering_context: rendering,
            },
        );
        Ok(())
    }

    pub fn close_tab(&mut self, id: TabId) -> bool {
        self.shared.deny_permission_requests_for_tab(id);
        self.shared.allow_unload_requests_for_tab(id);
        self.shared.frames.borrow_mut().remove(&id);
        self.shared.dirty_frames.borrow_mut().remove(&id);
        self.shared.paint_requests.borrow_mut().remove(&id);
        self.shared.frame_timestamps.borrow_mut().remove(&id);
        self.shared.backends.borrow_mut().remove(&id);
        self.shared.embedder_controls.borrow_mut().remove(&id);
        self.shared
            .pending_new_views
            .borrow_mut()
            .retain(|(parent, _)| *parent != id);
        self.shared.clear_glance_pending(id);
        self.tabs.remove(&id).is_some()
    }

    pub fn memory_stats(&self) -> EngineMemoryStats {
        EngineMemoryStats {
            tabs: self.tabs.len(),
            frames: self.shared.frames.borrow().len(),
            dirty_frames: self.shared.dirty_frames.borrow().len(),
            paint_requests: self.shared.paint_requests.borrow().len(),
            frame_timestamp_entries: self.shared.frame_timestamps.borrow().len(),
            frame_timestamps: self
                .shared
                .frame_timestamps
                .borrow()
                .values()
                .map(Vec::len)
                .sum(),
            permission_requests: self.shared.permission_requests.borrow().len(),
            embedder_controls: self.shared.embedder_controls.borrow().len(),
            backends: self.shared.backends.borrow().len(),
            pending_new_views: self.shared.pending_new_views.borrow().len(),
        }
    }

    pub fn tab(&self, id: TabId) -> Option<&EngineTab> {
        self.tabs.get(&id)
    }

    pub fn navigate(&self, id: TabId, url: &str) -> Result<()> {
        let url = Url::parse(url).with_context(|| format!("parsing URL {url}"))?;
        let Some(tab) = self.tabs.get(&id) else {
            return Err(anyhow!("tab not found"));
        };
        // Embedder-initiated loads do not pass through the constellation navigation
        // hook, so the fail-closed policy must be enforced here as well.
        if !self.shared.navigation_permitted(url.as_str()) {
            log::warn!(
                "fail-closed: denied embedder navigation to {url} (no active sandbox; set ZEN_UNSAFE_ALLOW_REMOTE=1 to override)"
            );
            self.shared.push(EngineEvent::NavigationBlocked {
                tab: id,
                url: url.to_string(),
            });
            return Ok(());
        }
        tab.webview.load(url);
        Ok(())
    }

    pub fn reload(&self, id: TabId) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.reload();
        true
    }

    /// Stop the pending top-level load and ask the current document to stop
    /// subresource loading. Servo keeps these as separate mechanisms.
    pub fn stop(&self, id: TabId) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.stop_load();
        tab.webview.evaluate_javascript("window.stop()", |_| {});
        true
    }

    pub fn go_back(&self, id: TabId) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        // The embedder-side can_go_back mirror can be stale in multiprocess use;
        // the constellation owns the authoritative session history and safely
        // ignores impossible traversals.
        tab.webview.go_back(1);
        true
    }

    pub fn go_forward(&self, id: TabId) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.go_forward(1);
        true
    }

    pub fn set_focused(&self, id: TabId, focused: bool) {
        if let Some(tab) = self.tabs.get(&id) {
            tab.webview.set_focused(focused);
        }
    }

    pub fn set_visible(&self, id: TabId, visible: bool) {
        if let Some(tab) = self.tabs.get(&id) {
            if visible {
                tab.webview.show();
            } else {
                tab.webview.hide();
            }
        }
    }

    pub fn resize(&self, id: TabId, size: PhysicalSize<u32>) {
        if let Some(tab) = self.tabs.get(&id) {
            tab.webview.resize(size);
        }
    }

    pub fn set_scale(&self, id: TabId, scale: f32) {
        if let Some(tab) = self.tabs.get(&id) {
            tab.webview
                .set_hidpi_scale_factor(euclid::Scale::new(scale));
        }
    }

    pub fn input(&self, id: TabId, event: InputEvent) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.notify_input_event(event);
        true
    }

    pub fn scroll(&self, id: TabId, scroll: Scroll, point: WebViewPoint) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.notify_scroll_event(scroll, point);
        true
    }

    pub fn zoom(&self, id: TabId, zoom: f32) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.set_page_zoom(zoom.clamp(0.3, 5.0));
        true
    }

    pub fn exit_fullscreen(&self, id: TabId) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.exit_fullscreen();
        true
    }

    pub fn theme(&self, dark: bool) {
        // Recorded so webviews created later (new/restored tabs) start with the
        // correct prefers-color-scheme instead of the default until the next toggle.
        self.shared.dark_theme.set(dark);
        let theme = if dark { Theme::Dark } else { Theme::Light };
        for tab in self.tabs.values() {
            tab.webview.notify_theme_change(theme);
            // Servo 0.9 updates prefers-color-scheme but does not always dirty
            // already-composited page pixels. A one-frame nearly transparent
            // overlay forces a full repaint without navigation or page-state loss.
            tab.webview.evaluate_javascript(
                "(() => { const root = document.documentElement; if (!root) return 'no-root'; window.dispatchEvent(new Event('resize')); const prior = root.style.transform; root.style.transform = 'translateZ(0)'; void root.offsetHeight; root.style.transform = prior; const overlay = document.createElement('div'); overlay.setAttribute('data-zen-theme-repaint', ''); overlay.style.cssText = 'position:fixed;inset:0;z-index:2147483647;pointer-events:none;background:rgba(0,0,0,0.001)'; root.appendChild(overlay); requestAnimationFrame(() => requestAnimationFrame(() => overlay.remove())); setTimeout(() => overlay.remove(), 150); return 'repaint'; })()",
                |_| {},
            );
            self.shared.request_paint(tab.id);
        }
    }

    pub fn evaluate<T: ToString>(
        &self,
        id: TabId,
        script: T,
        callback: impl FnOnce(Result<JSValue, JavaScriptEvaluationError>) + 'static,
    ) -> bool {
        let Some(tab) = self.tabs.get(&id) else {
            return false;
        };
        tab.webview.evaluate_javascript(script, callback);
        true
    }

    pub fn tab_count(&self) -> usize {
        self.tabs.len()
    }

    pub fn clear_site_data(&self) {
        let storage =
            servo::StorageType::Cookies | servo::StorageType::Local | servo::StorageType::Session;
        let manager = self.servo.site_data_manager();
        let sites: Vec<String> = manager
            .site_data(storage)
            .into_iter()
            .map(|site| site.name())
            .collect();
        let refs: Vec<&str> = sites.iter().map(String::as_str).collect();
        manager.clear_site_data(&refs, storage);
        manager.clear_cookies(None);
        self.servo.network_manager().clear_cache();
    }

    pub fn clear_site_data_for_url(&self, url: &str) -> bool {
        let Ok(url) = Url::parse(url) else {
            return false;
        };
        let servo_url = servo::ServoUrl::parse(url.as_str()).ok();
        let Some(host) = servo_url
            .as_ref()
            .and_then(net_traits::pub_domains::registered_domain_name)
            .map(|host| host.to_string())
        else {
            return false;
        };
        let storage =
            servo::StorageType::Cookies | servo::StorageType::Local | servo::StorageType::Session;
        self.servo
            .site_data_manager()
            .clear_site_data(&[host.as_str()], storage);
        true
    }

    fn process_pending_new_views(&mut self) {
        let pending: Vec<_> = self
            .shared
            .pending_new_views
            .borrow_mut()
            .drain(..)
            .collect();
        for (parent, request) in pending {
            let id = TabId::new();
            let size = self
                .tabs
                .get(&parent)
                .map(|tab| tab.rendering_context.size())
                .unwrap_or(PhysicalSize::new(1024, 768));
            let blank = Url::parse("about:blank").unwrap();
            if let Err(error) = self.create_tab_url(id, blank, size, 1.0, Some(request)) {
                log::error!("failed to create browser view requested by content: {error:#}");
            } else {
                self.shared
                    .push(EngineEvent::NewViewCreated { parent, tab: id });
                self.shared.push(EngineEvent::UrlChanged {
                    tab: id,
                    url: "about:blank".into(),
                });
            }
        }
    }
}

fn render_error(error: SurfmanError) -> anyhow::Error {
    anyhow!("creating GL rendering context: {error:?}")
}

struct ZenWebViewDelegate {
    tab: TabId,
    shared: Rc<SharedEngineState>,
}

impl WebViewDelegate for ZenWebViewDelegate {
    fn notify_url_changed(&self, _webview: WebView, url: Url) {
        self.shared.push(EngineEvent::UrlChanged {
            tab: self.tab,
            url: url.to_string(),
        });
    }

    fn notify_page_title_changed(&self, _webview: WebView, title: Option<String>) {
        self.shared.push(EngineEvent::TitleChanged {
            tab: self.tab,
            title,
        });
    }

    fn notify_status_text_changed(&self, _webview: WebView, status: Option<String>) {
        self.shared.push(EngineEvent::StatusChanged {
            tab: self.tab,
            status,
        });
    }

    fn notify_animating_changed(&self, _webview: WebView, animating: bool) {
        self.shared.push(EngineEvent::AnimatingChanged {
            tab: self.tab,
            animating,
        });
    }

    fn notify_load_status_changed(&self, _webview: WebView, status: LoadStatus) {
        self.shared.push(EngineEvent::LoadChanged {
            tab: self.tab,
            status: status.into(),
        });
    }

    fn notify_favicon_changed(&self, webview: WebView) {
        if let Some(favicon) = webview.favicon()
            && let Some(rgba) = convert_favicon_rgba(
                favicon.width,
                favicon.height,
                favicon.format,
                favicon.data(),
            )
        {
            self.shared.push(EngineEvent::FaviconChanged {
                tab: self.tab,
                width: favicon.width,
                height: favicon.height,
                rgba,
            });
        }
    }

    fn notify_new_frame_ready(&self, _webview: WebView) {
        self.shared.request_paint(self.tab);
        self.shared.push(EngineEvent::FrameReady { tab: self.tab });
    }

    fn notify_history_changed(&self, _webview: WebView, entries: Vec<Url>, current: usize) {
        self.shared.push(EngineEvent::HistoryChanged {
            tab: self.tab,
            entries: entries.into_iter().map(|url| url.to_string()).collect(),
            current,
        });
    }

    fn notify_fullscreen_state_changed(&self, _webview: WebView, fullscreen: bool) {
        self.shared.push(EngineEvent::FullscreenChanged {
            tab: self.tab,
            fullscreen,
        });
    }

    fn notify_closed(&self, _webview: WebView) {
        self.shared.push(EngineEvent::Closed { tab: self.tab });
    }

    fn notify_crashed(&self, _webview: WebView, reason: String, _backtrace: Option<String>) {
        self.shared.push(EngineEvent::Crashed {
            tab: self.tab,
            reason,
        });
    }

    fn request_navigation(&self, _webview: WebView, navigation_request: NavigationRequest) {
        let url = navigation_request.url.clone();
        let privileged = matches!(url.scheme(), "chrome" | "moz-extension" | "resource");
        self.shared.push(EngineEvent::NavigationRequested {
            tab: self.tab,
            url: url.to_string(),
        });
        let page_is_file = _webview.url().is_some_and(|page| page.scheme() == "file");
        if privileged {
            navigation_request.deny();
        } else if !data_url_navigation_permitted(url.scheme()) {
            log::warn!(
                "fail-closed: denied content-initiated data: navigation (protocol boundary)"
            );
            self.shared.push(EngineEvent::NavigationBlocked {
                tab: self.tab,
                url: "data:".to_string(),
            });
            navigation_request.deny();
        } else if !file_url_permitted_for_page(url.scheme(), page_is_file) {
            log::warn!(
                "fail-closed: denied content-initiated file: navigation to {url} (filesystem boundary)"
            );
            self.shared.push(EngineEvent::NavigationBlocked {
                tab: self.tab,
                url: url.to_string(),
            });
            navigation_request.deny();
        } else if !self.shared.navigation_permitted(url.as_ref()) {
            log::warn!(
                "fail-closed: denied remote navigation to {url} (no active sandbox; set ZEN_UNSAFE_ALLOW_REMOTE=1 to override)"
            );
            self.shared.push(EngineEvent::NavigationBlocked {
                tab: self.tab,
                url: url.to_string(),
            });
            navigation_request.deny();
        } else if self
            .shared
            .consume_glance_pending(self.tab, &url, _webview.url().as_ref())
        {
            self.shared.push(EngineEvent::GlanceRequested {
                tab: self.tab,
                url: url.to_string(),
            });
            navigation_request.deny();
        } else {
            navigation_request.allow();
        }
    }

    fn load_web_resource(&self, _webview: WebView, load: servo::WebResourceLoad) {
        // Full network gate: every HTTP/HTTPS resource load passes through this
        // hook, including subresources, fetch() and redirect hops that never
        // reach the navigation request hook.
        let url = load.request().url.clone();
        let url_string = url.to_string();
        let page_is_file = _webview.url().is_some_and(|page| page.scheme() == "file");
        if !load.request().is_for_main_frame
            && !file_url_permitted_for_page(url.scheme(), page_is_file)
        {
            log::warn!(
                "fail-closed: blocked file: subresource load of {url_string} (filesystem boundary)"
            );
            self.shared.push(EngineEvent::ResourceBlocked {
                tab: self.tab,
                url: url_string,
                main_frame: false,
            });
            let response = servo::WebResourceResponse::new(url.into_url());
            load.intercept(response).cancel();
            return;
        }
        if !self.shared.navigation_permitted(&url_string) {
            log::warn!(
                "fail-closed: blocked remote resource load of {url_string} (no active sandbox; set ZEN_UNSAFE_ALLOW_REMOTE=1 to override)"
            );
            self.shared.push(EngineEvent::ResourceBlocked {
                tab: self.tab,
                url: url_string,
                main_frame: load.request().is_for_main_frame,
            });
            let response = servo::WebResourceResponse::new(url.into_url());
            load.intercept(response).cancel();
        }
    }

    fn request_create_new(&self, _parent: WebView, request: CreateNewWebViewRequest) {
        self.shared
            .pending_new_views
            .borrow_mut()
            .push((self.tab, request));
    }

    fn request_permission(&self, webview: WebView, request: PermissionRequest) {
        let feature = format!("{:?}", request.feature()).to_lowercase();
        let origin = webview
            .url()
            .as_ref()
            .and_then(origin_string)
            .unwrap_or_default();
        self.shared.permission_requests.borrow_mut().push_back((
            self.tab,
            feature.clone(),
            origin,
            request,
        ));
        self.shared.push(EngineEvent::PermissionRequested {
            tab: self.tab,
            feature,
        });
    }

    fn request_unload(&self, _webview: WebView, unload_request: AllowOrDenyRequest) {
        // Bounded per-tab queue: one pending beforeunload prompt per tab. Additional
        // requests are allowed immediately rather than trapping the user behind
        // stacked invisible prompts.
        let already_pending = self
            .shared
            .unload_requests
            .borrow()
            .iter()
            .any(|(tab, _)| *tab == self.tab);
        if already_pending {
            unload_request.allow();
            return;
        }
        self.shared
            .unload_requests
            .borrow_mut()
            .push_back((self.tab, unload_request));
        self.shared
            .push(EngineEvent::UnloadRequested { tab: self.tab });
    }

    fn show_embedder_control(&self, _webview: WebView, control: EmbedderControl) {
        let description = match &control {
            EmbedderControl::SelectElement(_) => "select element",
            EmbedderControl::ColorPicker(_) => "color picker",
            EmbedderControl::FilePicker(_) => "file picker",
            EmbedderControl::InputMethod(_) => "input method",
            EmbedderControl::SimpleDialog(_) => "script dialog",
            EmbedderControl::ContextMenu(_) => "context menu",
            EmbedderControl::Tooltip(_) => "tooltip",
        }
        .to_string();
        self.shared
            .embedder_controls
            .borrow_mut()
            .entry(self.tab)
            .or_default()
            .push(control);
        self.shared.push(EngineEvent::EmbedderControlShown {
            tab: self.tab,
            description,
        });
    }

    fn hide_embedder_control(&self, _webview: WebView, control_id: servo::EmbedderControlId) {
        if let Some(controls) = self
            .shared
            .embedder_controls
            .borrow_mut()
            .get_mut(&self.tab)
        {
            controls.retain(|control| control.id() != control_id);
        }
        self.shared.push(EngineEvent::EmbedderControlHidden {
            tab: self.tab,
            control: control_id,
        });
    }

    fn show_console_message(
        &self,
        _webview: WebView,
        level: servo::ConsoleLogLevel,
        message: String,
    ) {
        self.shared.push(EngineEvent::ConsoleMessage {
            tab: self.tab,
            level: format!("{level:?}"),
            message,
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pinned_link_auto_glance_only_opens_for_cross_origin_targets() {
        let shared = SharedEngineState::default();
        let tab = TabId::new();
        let current = Url::parse("http://127.0.0.1:8123/host.html").unwrap();
        let same_origin = Url::parse("http://127.0.0.1:8123/second.html").unwrap();
        let cross_origin = Url::parse("http://localhost:8123/second.html").unwrap();
        shared.set_auto_glance_pending(tab);
        assert!(!shared.consume_glance_pending(tab, &same_origin, Some(&current)));
        shared.set_auto_glance_pending(tab);
        assert!(shared.consume_glance_pending(tab, &cross_origin, Some(&current)));
        shared.set_glance_pending(tab);
        assert!(shared.consume_glance_pending(tab, &same_origin, Some(&current)));
        assert!(!shared.consume_glance_pending(tab, &same_origin, Some(&current)));
    }

    #[test]
    fn config_default_is_fail_closed_unsandboxed() {
        // The default is honest, not "secure": multiprocess isolation without a sandbox,
        // no remote navigation without an explicit opt-in. Servo's Linux sandbox is
        // unstable upstream (see docs/SECURITY.md), so content is unsandboxed by default
        // and the remote-navigation gate is what enforces the fail-closed posture.
        let config = EngineConfig::default();
        assert!(config.multiprocess);
        assert!(!config.sandbox);
        assert!(!config.temporary_storage);
        assert!(!config.allow_remote_unsandboxed);
    }

    #[test]
    fn loopback_gate_matches_only_loopback_and_local_schemes() {
        assert!(is_loopback_or_local_scheme("http://127.0.0.1:8123/x"));
        assert!(is_loopback_or_local_scheme("http://localhost/a"));
        assert!(is_loopback_or_local_scheme("http://[::1]:9/"));
        assert!(is_loopback_or_local_scheme("about:blank"));
        assert!(is_loopback_or_local_scheme("data:text/html,hi"));
        assert!(is_loopback_or_local_scheme("file:///tmp/x"));
        assert!(!is_loopback_or_local_scheme("https://example.com"));
        assert!(!is_loopback_or_local_scheme("http://192.168.1.1"));
        assert!(!is_loopback_or_local_scheme("https://127.0.0.1.evil.test"));
    }

    #[test]
    fn file_url_boundary_allows_only_local_pages_to_reference_files() {
        assert!(!file_url_permitted_for_page("file", false));
        assert!(file_url_permitted_for_page("file", true));
        assert!(file_url_permitted_for_page("http", false));
        assert!(file_url_permitted_for_page("data", false));
    }

    #[test]
    fn data_url_navigation_is_denied_to_content() {
        assert!(!data_url_navigation_permitted("data"));
        assert!(data_url_navigation_permitted("http"));
        assert!(data_url_navigation_permitted("file"));
    }

    #[test]
    fn normalized_origins_include_scheme_host_and_port() {
        assert_eq!(
            normalized_origin("https://Example.COM/path"),
            Some("https://example.com:443".into())
        );
        assert_eq!(
            normalized_origin("http://example.com:8080/path"),
            Some("http://example.com:8080".into())
        );
        assert_eq!(
            normalized_origin("https://[2001:db8::1]/"),
            Some("https://[2001:db8::1]:443".into())
        );
        assert_eq!(normalized_origin("file:///tmp/test"), None);
    }

    #[test]
    fn temporary_storage_disables_engine_config_dir() {
        let mut config = EngineConfig::default();
        assert_eq!(servo_config_dir(&config), Some(config.config_dir.clone()));
        config.temporary_storage = true;
        assert_eq!(servo_config_dir(&config), None);
    }

    #[test]
    fn bounded_timestamp_ring_evicts_oldest_and_keeps_newest() {
        let mut values = Vec::new();
        for value in 0..300 {
            push_bounded(&mut values, value, 256);
        }
        assert_eq!(values.len(), 256);
        assert_eq!(values.first(), Some(&44));
        assert_eq!(values.last(), Some(&299));
    }

    #[test]
    fn security_env_flag_parser_is_strict_tri_state() {
        let env = |pairs: &[(&str, &str)]| {
            let owned: Vec<(String, String)> = pairs
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect();
            parse_security_env(move |name| {
                owned
                    .iter()
                    .find(|(key, _)| key == name)
                    .map(|(_, value)| value.clone())
            })
        };
        // Absent means off.
        let flags = env(&[]);
        assert!(!flags.allow_remote_unsandboxed);
        assert!(flags.invalid.is_empty());
        // Exactly "1" enables.
        assert!(env(&[("ZEN_UNSAFE_ALLOW_REMOTE", "1")]).allow_remote_unsandboxed);
        // "0", empty, "true" and junk must NOT enable remote access — this is the
        // regression for the presence-check hole where `ZEN_UNSAFE_ALLOW_REMOTE=0`
        // or an empty value was treated as opt-in.
        for bad in ["0", "", "true", "yes", "2", " 1", "1 "] {
            let flags = env(&[("ZEN_UNSAFE_ALLOW_REMOTE", bad)]);
            assert!(
                !flags.allow_remote_unsandboxed,
                "value {bad:?} must not enable remote access"
            );
            assert_eq!(
                flags.invalid.len(),
                1,
                "invalid value {bad:?} must be reported for a visible warning"
            );
            assert!(flags.invalid[0].contains("ZEN_UNSAFE_ALLOW_REMOTE"));
        }
        // Sandbox flags follow the same tri-state rule.
        assert!(env(&[("ZEN_ENABLE_SANDBOX", "1")]).sandbox_requested);
        assert!(!env(&[("ZEN_ENABLE_SANDBOX", "0")]).sandbox_requested);
        assert!(env(&[("ZEN_DISABLE_SANDBOX", "1")]).sandbox_disabled);
        // Contradictory flags are detected only when both are exactly enabled.
        assert!(
            env(&[("ZEN_ENABLE_SANDBOX", "1"), ("ZEN_DISABLE_SANDBOX", "1")])
                .contradictory_sandbox_flags()
        );
        assert!(
            !env(&[("ZEN_ENABLE_SANDBOX", "1"), ("ZEN_DISABLE_SANDBOX", "0")])
                .contradictory_sandbox_flags()
        );
    }

    #[test]
    fn loopback_detection_covers_ipv4_ipv6_and_localhost_edge_forms() {
        // Loopback forms that must be treated as local.
        for local in [
            "http://127.0.0.1/",
            "http://127.0.0.2:8080/x",
            "https://127.1/",
            "ws://127.0.0.1:8123/",
            "wss://127.0.0.1/",
            "http://[::1]/",
            "http://[0:0:0:0:0:0:0:1]:9000/",
            "http://localhost/",
            "http://LOCALHOST:8080/",
            // WHATWG host parsing normalizes hex/decimal IPv4 spellings of
            // loopback before this check sees the host.
            "http://0x7f000001/",
            "http://2130706433/",
        ] {
            assert!(
                is_loopback_or_local_scheme(local),
                "{local} must be treated as loopback/local"
            );
        }
        // Non-loopback network forms that must be treated as remote.
        for remote in [
            "http://example.com/",
            "https://172.16.0.1/",
            "ws://192.168.1.1/",
            "wss://10.0.0.1/",
            "http://[::2]/",
            "http://localhost./", // trailing dot is NOT the localhost name; fail-closed
        ] {
            assert!(
                !is_loopback_or_local_scheme(remote),
                "{remote} must be treated as remote"
            );
        }
        // Non-network schemes confine locally (they are further restricted by
        // the filesystem/protocol boundary, not relaxed here).
        for scheme in ["file:///etc/passwd", "data:text/html,x", "about:blank"] {
            assert!(is_loopback_or_local_scheme(scheme));
        }
    }

    #[test]
    fn favicon_conversion_bounds_dimensions_bytes_and_formats() {
        let rgb = convert_favicon_rgba(1, 1, servo::PixelFormat::RGB8, &[1, 2, 3]).unwrap();
        assert_eq!(rgb, vec![1, 2, 3, 255]);
        let bgra = convert_favicon_rgba(1, 1, servo::PixelFormat::BGRA8, &[3, 2, 1, 4]).unwrap();
        assert_eq!(bgra, vec![1, 2, 3, 4]);
        assert!(convert_favicon_rgba(1, 1, servo::PixelFormat::RGB8, &[1, 2]).is_none());
        assert!(convert_favicon_rgba(513, 1, servo::PixelFormat::K8, &[0; 513]).is_none());
        assert!(
            convert_favicon_rgba(512, 512, servo::PixelFormat::RGBA8, &vec![0; 512 * 512 * 4])
                .is_some()
        );
        assert!(
            convert_favicon_rgba(512, 513, servo::PixelFormat::K8, &vec![0; 512 * 513]).is_none()
        );
    }
}
