//! Native GPUI browser chrome.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ely_core::buttons::{ButtonVariant, IconButton};
use ely_core::forms::{Input, InputEvent, TextInput};
use ely_core::primitives::{DragGhost, IconName};
use ely_core::theme::{ActiveTheme, Mode, Theme};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::{
    App, ClickEvent, Context, DragMoveEvent, EmptyView, Entity, FocusHandle, Focusable,
    ImageSource, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, Render, RenderImage, ScrollDelta, ScrollEvent, Subscription, Window, actions,
    div, img, prelude::*, px,
};
use image::Frame;
use smallvec::SmallVec;
use zen_engine::{EngineConfig, EngineEvent, EngineLoadStatus, EngineRuntime, servo};
use zen_profiles::Profile;
use zen_state::{
    BrowserState, CompactMode, LoadState, PermissionDecision, SplitLayout, TabId, ThemeMode,
    normalize_url_or_search,
};

actions!(
    zen_browser,
    [
        NewTab,
        CloseTab,
        ReopenTab,
        FocusAddress,
        Reload,
        Stop,
        GoBack,
        GoForward,
        NextTab,
        PreviousTab,
        CommandPalette,
        ToggleCompact,
        ToggleTheme,
        ToggleBookmark,
        ShowHistory,
        ShowDownloads,
        FindInPage,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        SplitHorizontal,
        SplitVertical,
        SplitGrid,
        Unsplit,
        CloseOverlays,
    ]
);

pub const SIDEBAR_WIDTH: f32 = 280.0;
pub const TOOLBAR_HEIGHT: f32 = 56.0;
pub const FIND_HEIGHT: f32 = 40.0;

#[derive(Clone, Debug)]
struct Pane {
    tab: TabId,
    x: f32,
    y: f32,
    width: f32,
    height: f32,
}

struct BrowserTabDrag {
    owner: gpui::EntityId,
    tab: TabId,
}

struct SplitDividerDrag {
    owner: gpui::EntityId,
    group: String,
    horizontal: bool,
    index: usize,
    partner: usize,
    start: Vec<f32>,
    anchor: Rc<Cell<Option<gpui::Pixels>>>,
}

fn shifted_split_ratios(
    start: &[f32],
    index: usize,
    partner: usize,
    delta: f32,
    floor: f32,
) -> Vec<f32> {
    let pair = start[index] + start[partner];
    let floor = floor.min(pair / 2.0);
    let left = (start[index] + delta).clamp(floor, pair - floor);
    let mut next = start.to_vec();
    next[index] = left;
    next[partner] = pair - left;
    next
}

pub struct BrowserView {
    profile: Profile,
    state: BrowserState,
    engine: Option<EngineRuntime>,
    engine_error: Option<String>,
    address: Entity<TextInput>,
    palette_input: Entity<TextInput>,
    find_input: Entity<TextInput>,
    prompt_input: Entity<TextInput>,
    web_focus: FocusHandle,
    frame_cache: HashMap<TabId, Arc<RenderImage>>,
    show_palette: bool,
    show_history: bool,
    show_downloads: bool,
    show_bookmarks: bool,
    show_settings: bool,
    find_visible: bool,
    find_matches: Option<usize>,
    find_result: Rc<RefCell<Option<usize>>>,
    status: String,
    content_size: (u32, u32),
    pane_sizes: HashMap<TabId, (u32, u32, u32)>,
    panes: Vec<Pane>,
    _glance: Option<TabId>,
    split_selection: Vec<TabId>,
    permission_request: Option<(TabId, String, servo::PermissionRequest)>,
    address_query: String,
    embedder_controls: HashMap<TabId, Vec<servo::EmbedderControl>>,
    pending_mouse_inputs: std::collections::VecDeque<(TabId, servo::InputEvent)>,
    web_notifications: std::collections::VecDeque<(String, String)>,
    web_fullscreen: bool,
    _subscriptions: Vec<Subscription>,
}

impl BrowserView {
    pub fn new(
        profile: Profile,
        mut state: BrowserState,
        private: bool,
        preload_tabs: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        if state.tabs.is_empty() {
            state.new_tab("about:blank", private);
        }
        if state.active_tab.is_none() {
            state.active_tab = state.tabs.last().map(|tab| tab.id);
        }

        let mut config = EngineConfig {
            config_dir: profile
                .prepare_engine_dir()
                .unwrap_or_else(|_| profile.root.join("engine")),
            temporary_storage: private,
            ..EngineConfig::default()
        };
        if std::env::var("ZEN_DISABLE_MULTIPROCESS").is_ok() {
            config.multiprocess = false;
        }
        if std::env::var("ZEN_ENABLE_SANDBOX").is_ok() {
            config.sandbox = true;
        }
        if std::env::var("ZEN_DISABLE_SANDBOX").is_ok() {
            config.sandbox = false;
        }

        let (wake_sender, wake_receiver) = unbounded();
        let engine = match EngineRuntime::new(config, wake_sender) {
            Ok(engine) => Some(engine),
            Err(error) => {
                log::error!("engine init failed: {error:#}");
                None
            }
        };
        let engine_error = if engine.is_none() {
            Some(
                "Servo engine failed to initialize; browser chrome is running without web content"
                    .into(),
            )
        } else {
            None
        };
        let mut wake_receiver = wake_receiver;
        cx.spawn(async move |this, cx| {
            while wake_receiver.next().await.is_some() {
                if this.update(cx, |view, cx| view.pump_engine(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(33))
                    .await;
                if this.update(cx, |view, cx| view.pump_engine(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(5)).await;
                if this.update(cx, |view, _| view.save_session()).is_err() {
                    break;
                }
            }
        })
        .detach();

        let address = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Search or enter address")
                .label("Address")
        });
        let palette_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Search tabs, bookmarks, commands")
                .label("Command palette")
        });
        let find_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Find in page")
                .label("Find in page")
        });
        let prompt_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Response")
                .label("Web page prompt")
        });
        let mut subscriptions = Vec::new();
        subscriptions.push(
            cx.subscribe(&address, |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    let text = input.read(cx).text().to_string();
                    let active_url = this
                        .state
                        .active_tab
                        .and_then(|active| this.state.tab(active))
                        .map(|tab| tab.url.as_str());
                    this.address_query = if Some(text.as_str()) == active_url {
                        String::new()
                    } else {
                        text
                    };
                    cx.notify();
                }
                if *event == InputEvent::Submit {
                    let text = input.read(cx).text().to_string();
                    this.address_query.clear();
                    this.navigate_active(&text, cx);
                }
            }),
        );
        subscriptions.push(
            cx.subscribe(&find_input, |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Changed || *event == InputEvent::Submit {
                    let query = input.read(cx).text().to_string();
                    this.find_in_page(&query);
                }
            }),
        );
        subscriptions.push(
            cx.subscribe(&palette_input, |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Submit {
                    let query = input.read(cx).text().to_string();
                    this.execute_palette_query(&query, cx);
                }
            }),
        );
        subscriptions.push(cx.on_release(|this, _| {
            this.save_session();
            this.profile.mark_clean_shutdown();
        }));

        let mut view = Self {
            profile,
            state,
            engine,
            engine_error,
            address,
            palette_input,
            find_input,
            prompt_input,
            web_focus: cx.focus_handle().tab_stop(true),
            frame_cache: HashMap::new(),
            show_palette: false,
            show_history: false,
            show_downloads: false,
            show_bookmarks: false,
            show_settings: false,
            find_visible: false,
            find_matches: None,
            find_result: Rc::new(RefCell::new(None)),
            status: String::new(),
            content_size: (1024, 768),
            pane_sizes: HashMap::new(),
            panes: Vec::new(),
            _glance: None,
            split_selection: Vec::new(),
            permission_request: None,
            address_query: String::new(),
            embedder_controls: HashMap::new(),
            pending_mouse_inputs: std::collections::VecDeque::new(),
            web_notifications: std::collections::VecDeque::new(),
            web_fullscreen: false,
            _subscriptions: subscriptions,
        };
        if let Some(active) = view.state.active_tab {
            let url = view
                .state
                .tab(active)
                .map(|tab| tab.url.clone())
                .unwrap_or_else(|| "about:blank".into());
            view.create_engine_tab(active, &url);
            view.address.update(cx, |input, cx| input.set_text(url, cx));
            view.address_query.clear();
        }
        if preload_tabs {
            let tabs = view
                .state
                .tabs
                .iter()
                .map(|tab| (tab.id, tab.url.clone()))
                .collect::<Vec<_>>();
            for (tab, url) in tabs {
                view.create_engine_tab(tab, &url);
            }
        }
        let focus = view.web_focus.clone();
        focus.focus(window, cx);
        view
    }

    pub fn state(&self) -> &BrowserState {
        &self.state
    }

    pub fn save_session(&self) {
        if let Err(error) = self.profile.save_session(&self.state) {
            log::error!("session save failed: {error:#}");
        }
    }

    fn queue_mouse_input(&mut self, tab: TabId, event: servo::InputEvent) {
        self.pending_mouse_inputs.push_back((tab, event));
    }

    fn pump_engine(&mut self, cx: &mut Context<Self>) {
        let shared = {
            let Some(engine) = &mut self.engine else {
                return;
            };
            engine.spin();
            engine.shared()
        };
        let events = shared.drain_events();
        let mut changed = !events.is_empty();
        for event in events {
            self.handle_engine_event(event, cx);
        }
        if self.permission_request.is_none()
            && let Some(active) = self.state.active_tab
            && let Some((feature, request)) = shared.take_permission_request(active)
        {
            let host = self
                .state
                .tab(active)
                .and_then(|tab| servo::ServoUrl::parse(&tab.url).ok())
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_default();
            match self.state.permission_decision(&host, &feature) {
                PermissionDecision::Allow => request.allow(),
                PermissionDecision::Deny => request.deny(),
                PermissionDecision::Ask => {
                    self.permission_request = Some((active, feature, request));
                    changed = true;
                }
            }
        }
        for (tab, control) in shared.drain_controls() {
            if let servo::EmbedderControl::SimpleDialog(servo::SimpleDialog::Prompt(prompt)) =
                &control
            {
                let value = prompt.current_value().to_string();
                self.prompt_input
                    .update(cx, |input, cx| input.set_text(value, cx));
            }
            match control {
                servo::EmbedderControl::InputMethod(_) => {}
                servo::EmbedderControl::Tooltip(tooltip) => {
                    self.status = tooltip.text;
                }
                control => {
                    self.embedder_controls.entry(tab).or_default().push(control);
                    changed = true;
                }
            }
        }
        if let Some(matches) = self.find_result.borrow_mut().take() {
            self.find_matches = Some(matches);
            changed = true;
        }
        for tab in &self.state.tabs {
            if let Some(frame) = shared.take_frame(tab.id) {
                let old = self.frame_cache.get(&tab.id).map(|image| image.id);
                let render = render_image(frame);
                if old != Some(render.id) {
                    self.frame_cache.insert(tab.id, render);
                    changed = true;
                }
            }
        }
        if let Some(glance) = self._glance
            && let Some(frame) = shared.take_frame(glance)
        {
            let old = self.frame_cache.get(&glance).map(|image| image.id);
            let render = render_image(frame);
            if old != Some(render.id) {
                self.frame_cache.insert(glance, render);
                changed = true;
            }
        }
        if let Some((tab, input)) = self.pending_mouse_inputs.pop_front() {
            let select_opening_click_release = matches!(
                &input,
                servo::InputEvent::MouseButton(event)
                    if event.action == servo::MouseButtonAction::Up
                        && event.button == servo::MouseButton::Primary
            ) && self
                .embedder_controls
                .get(&tab)
                .and_then(|controls| controls.first())
                .is_some_and(|control| matches!(control, servo::EmbedderControl::SelectElement(_)));
            if !select_opening_click_release && let Some(engine) = &self.engine {
                engine.input(tab, input);
            }
        }
        if changed {
            cx.notify();
        }
    }

    fn handle_engine_event(&mut self, event: EngineEvent, cx: &mut Context<Self>) {
        match event {
            EngineEvent::UrlChanged { tab, url } => {
                let private = self.state.tab(tab).is_some_and(|tab| tab.private);
                if let Some(item) = self.state.tab_mut(tab) {
                    item.url = url.clone();
                }
                if self.state.active_tab == Some(tab) {
                    self.address
                        .update(cx, |input, cx| input.set_text(url.clone(), cx));
                    self.address_query.clear();
                }
                if !matches!(url.as_str(), "about:blank" | "about:srcdoc") {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |time| time.as_secs() as i64);
                    self.state.add_history(url, "", now, private);
                }
            }
            EngineEvent::TitleChanged { tab, title } => {
                if let Some(item) = self.state.tab_mut(tab)
                    && let Some(title) = title.filter(|title| !title.trim().is_empty())
                {
                    item.title = title;
                }
            }
            EngineEvent::LoadChanged { tab, status } => {
                if let Some(item) = self.state.tab_mut(tab) {
                    item.load = Some(match status {
                        EngineLoadStatus::Started | EngineLoadStatus::HeadParsed => {
                            LoadState::Loading
                        }
                        EngineLoadStatus::Complete | EngineLoadStatus::Stopped => {
                            LoadState::Complete
                        }
                    });
                }
            }
            EngineEvent::Crashed { tab, reason } => {
                if let Some(item) = self.state.tab_mut(tab) {
                    item.load = Some(LoadState::Crashed(reason.clone()));
                }
                self.status = format!("Tab crashed: {reason}");
            }
            EngineEvent::Closed { tab } => {
                self.close_tab(tab);
            }
            EngineEvent::NewViewCreated { parent: _, tab } => {
                self.state.new_tab("about:blank", false);
                if let Some(last) = self.state.tabs.last_mut() {
                    last.id = tab;
                }
                self.state.active_tab = Some(tab);
            }
            EngineEvent::GlanceRequested { url, .. } => {
                let glance = TabId::new();
                if let Some(engine) = &mut self.engine {
                    match engine.create_tab(glance, &url, dpi::PhysicalSize::new(900, 620), 1.0) {
                        Ok(()) => {
                            self._glance = Some(glance);
                            self.status = "Glance opened".into();
                        }
                        Err(error) => {
                            log::error!("creating glance view failed: {error:#}");
                            self.status = "Could not open glance".into();
                        }
                    }
                }
            }
            EngineEvent::EmbedderControlHidden { tab, control } => {
                if let Some(controls) = self.embedder_controls.get_mut(&tab) {
                    controls.retain(|item| item.id() != control);
                }
                self.status = "Web control closed".into();
            }
            EngineEvent::PermissionRequested { feature, .. } => {
                self.status = format!("Permission requested: {feature}");
            }
            EngineEvent::EmbedderControlShown { description, .. } => {
                self.status = format!("Web control opened: {description}");
            }
            EngineEvent::StatusChanged { status, .. } => {
                self.status = status.unwrap_or_default();
            }
            EngineEvent::NotificationShown { title, body, .. } => {
                self.web_notifications.push_back((title, body));
                while self.web_notifications.len() > 3 {
                    self.web_notifications.pop_front();
                }
            }
            EngineEvent::FullscreenChanged { fullscreen, .. } => {
                self.web_fullscreen = fullscreen;
            }
            EngineEvent::ConsoleMessage { .. }
            | EngineEvent::HistoryChanged { .. }
            | EngineEvent::FrameReady { .. }
            | EngineEvent::AnimatingChanged { .. }
            | EngineEvent::FaviconChanged { .. }
            | EngineEvent::NavigationRequested { .. }
            | EngineEvent::NewViewRequested { .. } => {}
        }
    }

    fn create_engine_tab(&mut self, id: TabId, url: &str) {
        let Some(engine) = &mut self.engine else {
            return;
        };
        let (width, height) = self.content_size;
        if engine.tab(id).is_none()
            && let Err(error) = engine.create_tab(
                id,
                url,
                dpi::PhysicalSize::new(width.max(1), height.max(1)),
                1.0,
            )
        {
            log::error!("creating engine tab failed: {error:#}");
            self.status = "Could not create web view".into();
        }
    }

    fn navigate_active(&mut self, input: &str, cx: &mut Context<Self>) {
        let url = normalize_url_or_search(input, &self.state.settings.search_engine);
        if let Some(active) = self.state.active_tab {
            if self
                .engine
                .as_ref()
                .is_some_and(|engine| engine.tab(active).is_some())
            {
                if let Some(engine) = &self.engine
                    && let Err(error) = engine.navigate(active, &url)
                {
                    self.status = format!("Navigation failed: {error:#}");
                }
            } else {
                self.create_engine_tab(active, &url);
            }
            if let Some(tab) = self.state.tab_mut(active) {
                tab.url = url.clone();
                tab.load = Some(LoadState::Loading);
            }
        }
        cx.notify();
    }

    fn new_tab(&mut self, url: &str, private: bool, cx: &mut Context<Self>) {
        let id = self.state.new_tab(url, private);
        self.create_engine_tab(id, url);
        self.address.update(cx, |input, cx| input.set_text(url, cx));
        cx.notify();
    }

    fn close_tab(&mut self, id: TabId) {
        if let Some(engine) = &mut self.engine {
            engine.close_tab(id);
        }
        self.frame_cache.remove(&id);
        self.state.close_tab(id);
        if let Some(active) = self.state.active_tab {
            let url = self
                .state
                .tab(active)
                .map(|tab| tab.url.clone())
                .unwrap_or_else(|| "about:blank".into());
            self.create_engine_tab(active, &url);
        }
    }

    fn reopen_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.state.reopen_closed_tab() {
            let url = self
                .state
                .tab(id)
                .map(|tab| tab.url.clone())
                .unwrap_or_else(|| "about:blank".into());
            self.create_engine_tab(id, &url);
            cx.notify();
        }
    }

    fn select_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.state.select_tab(id) {
            let url = self
                .state
                .tab(id)
                .map(|tab| tab.url.clone())
                .unwrap_or_else(|| "about:blank".into());
            self.create_engine_tab(id, &url);
            self.address.update(cx, |input, cx| input.set_text(url, cx));
            if let Some(engine) = &self.engine {
                for tab in self
                    .state
                    .tabs
                    .iter()
                    .filter(|tab| tab.workspace == self.state.active_workspace)
                {
                    engine.set_focused(tab.id, tab.id == id);
                }
            }
            cx.notify();
        }
    }

    fn step_tab(&mut self, direction: isize, cx: &mut Context<Self>) {
        let tabs: Vec<_> = self
            .state
            .ordered_workspace_tabs(self.state.active_workspace)
            .into_iter()
            .map(|tab| tab.id)
            .collect();
        if tabs.is_empty() {
            return;
        }
        let current = self
            .state
            .active_tab
            .and_then(|active| tabs.iter().position(|id| *id == active))
            .unwrap_or(0) as isize;
        let next = (current + direction).rem_euclid(tabs.len() as isize) as usize;
        self.select_tab(tabs[next], cx);
    }

    fn active_engine_call(&self, f: impl FnOnce(&EngineRuntime, TabId)) {
        if let (Some(engine), Some(active)) = (&self.engine, self.state.active_tab) {
            f(engine, active);
        }
    }

    fn focus_address(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.address.read(cx).focus().clone();
        window.focus(&focus, cx);
        window.dispatch_action(Box::new(ely_core::forms::SelectAll), cx);
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let dark = !cx.theme().is_dark();
        Theme::set_mode_now(if dark { Mode::Dark } else { Mode::Light }, cx);
        self.state.settings.theme = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        if let Some(engine) = &self.engine {
            engine.theme(dark);
        }
    }

    fn toggle_compact(&mut self, cx: &mut Context<Self>) {
        self.state.settings.compact = match self.state.settings.compact {
            CompactMode::Off => CompactMode::HideBoth,
            _ => CompactMode::Off,
        };
        cx.notify();
    }

    fn zoom(&mut self, delta: f32, reset: bool, cx: &mut Context<Self>) {
        if let Some(active) = self.state.active_tab {
            let zoom = if reset {
                1.0
            } else {
                self.state.tab(active).map_or(1.0, |tab| tab.zoom) + delta
            }
            .clamp(0.3, 5.0);
            if let Some(tab) = self.state.tab_mut(active) {
                tab.zoom = zoom;
            }
            self.active_engine_call(|engine, id| {
                engine.zoom(id, zoom);
            });
            cx.notify();
        }
    }

    fn find_in_page(&mut self, query: &str) {
        self.find_matches = None;
        *self.find_result.borrow_mut() = None;
        if query.trim().is_empty() {
            return;
        }
        let quoted = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".to_string());
        let script = format!(
            "(() => {{ const q = {quoted}; const hay = (document.body?.innerText || '').toLowerCase(); const needle = q.toLowerCase(); const count = needle ? hay.split(needle).length - 1 : 0; if (window.find) window.find(q, false, false, true, false, false, false); return count; }})()"
        );
        let result_cell = self.find_result.clone();
        self.active_engine_call(|engine, id| {
            engine.evaluate(id, script, move |result| {
                if let Ok(servo::JSValue::Number(count)) = result {
                    *result_cell.borrow_mut() = Some(count.max(0.0) as usize);
                }
            });
        });
    }

    fn execute_palette_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let query_lower = query.to_lowercase();
        if let Some(tab) = self
            .state
            .search_tabs(query)
            .first()
            .copied()
            .map(|tab| tab.id)
        {
            self.select_tab(tab, cx);
        } else if let Some(url) = self
            .state
            .bookmarks
            .iter()
            .find(|bookmark| {
                bookmark.title.to_lowercase().contains(&query_lower)
                    || bookmark.url.to_lowercase().contains(&query_lower)
            })
            .map(|bookmark| bookmark.url.clone())
        {
            self.navigate_active(&url, cx);
        } else if let Some(url) = self
            .state
            .history
            .iter()
            .rev()
            .find(|entry| {
                entry.title.to_lowercase().contains(&query_lower)
                    || entry.url.to_lowercase().contains(&query_lower)
            })
            .map(|entry| entry.url.clone())
        {
            self.navigate_active(&url, cx);
        } else if query_lower.contains("history") {
            self.show_history = true;
        } else if query_lower.contains("download") {
            self.show_downloads = true;
        } else if query_lower.contains("settings") {
            self.show_settings = true;
        } else if query_lower.contains("compact") {
            self.toggle_compact(cx);
        } else if !query.trim().is_empty() {
            self.navigate_active(query, cx);
        }
        self.show_palette = false;
        cx.notify();
    }

    fn split_active_with_recent(&mut self, layout: SplitLayout, cx: &mut Context<Self>) {
        let workspace_tabs: Vec<_> = self
            .state
            .ordered_workspace_tabs(self.state.active_workspace)
            .into_iter()
            .map(|tab| tab.id)
            .collect();
        if workspace_tabs.len() < 2 {
            self.status = "Split view needs at least two tabs".into();
            cx.notify();
            return;
        }
        let mut selected: Vec<TabId> = self
            .split_selection
            .iter()
            .copied()
            .filter(|id| workspace_tabs.contains(id))
            .collect();
        if let Some(active) = self
            .state
            .active_tab
            .filter(|active| workspace_tabs.contains(active))
            && !selected.contains(&active)
        {
            selected.insert(0, active);
        }
        if selected.len() < 2
            && let Some(active) = self.state.active_tab
        {
            selected = workspace_tabs
                .iter()
                .copied()
                .filter(|id| *id == active || !selected.contains(id))
                .take(if layout == SplitLayout::Grid { 4 } else { 2 })
                .collect();
            if !selected.contains(&active) {
                selected.insert(0, active);
                selected.truncate(if layout == SplitLayout::Grid { 4 } else { 2 });
            }
        }
        selected.truncate(if layout == SplitLayout::Grid { 4 } else { 2 });
        if selected.len() < 2 {
            self.status = "Select at least two tabs for split view".into();
            cx.notify();
            return;
        }
        for id in &selected {
            if let Some(tab) = self.state.tab(*id) {
                let url = tab.url.clone();
                self.create_engine_tab(*id, &url);
            }
        }
        if self.state.split_tabs(selected, layout).is_some() {
            self.split_selection.clear();
            self.status = "Split view enabled".into();
        }
        cx.notify();
    }

    fn unsplit_active(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.state.active_tab
            && let Some(group) = self.state.split_for_tab(active).cloned()
        {
            self.state.unsplit(&group.id);
        }
        cx.notify();
    }

    fn sidebar_visible(&self) -> bool {
        !matches!(
            self.state.settings.compact,
            CompactMode::HideSidebar | CompactMode::HideBoth
        )
    }

    fn toolbar_visible(&self) -> bool {
        !matches!(
            self.state.settings.compact,
            CompactMode::HideToolbar | CompactMode::HideBoth
        )
    }

    fn content_origin(&self) -> (f32, f32) {
        let x = if self.sidebar_visible() && !self.state.settings.sidebar_right {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        let y = if self.toolbar_visible() {
            TOOLBAR_HEIGHT
        } else {
            0.0
        } + if self.find_visible { FIND_HEIGHT } else { 0.0 };
        (x, y)
    }

    fn content_rect(&self, viewport: gpui::Size<gpui::Pixels>) -> (f32, f32, f32, f32) {
        let (x, y) = self.content_origin();
        let sidebar = if self.sidebar_visible() {
            SIDEBAR_WIDTH
        } else {
            0.0
        };
        let width = (f32::from(viewport.width) - sidebar).max(1.0);
        let height = (f32::from(viewport.height) - y).max(1.0);
        (x, y, width, height)
    }

    fn forward_key(&self, key: &gpui::Keystroke, down: bool) {
        let Some(active) = self.state.active_tab else {
            return;
        };
        let key_text = key.key_char.as_deref().unwrap_or(&key.key);
        let mapped = match key.key.as_str() {
            "enter" => "Enter",
            "backspace" => "Backspace",
            "tab" => "Tab",
            "escape" => "Escape",
            "delete" => "Delete",
            "left" => "ArrowLeft",
            "right" => "ArrowRight",
            "up" => "ArrowUp",
            "down" => "ArrowDown",
            "home" => "Home",
            "end" => "End",
            "pageup" => "PageUp",
            "pagedown" => "PageDown",
            "space" => " ",
            _ => key_text,
        };
        let key_value = if mapped.chars().count() == 1 {
            servo::Key::Character(mapped.into())
        } else {
            mapped
                .parse::<servo::Key>()
                .unwrap_or_else(|_| servo::Key::Character(mapped.into()))
        };
        let mut modifiers = servo::Modifiers::empty();
        if key.modifiers.control {
            modifiers |= servo::Modifiers::CONTROL;
        }
        if key.modifiers.alt {
            modifiers |= servo::Modifiers::ALT;
        }
        if key.modifiers.shift {
            modifiers |= servo::Modifiers::SHIFT;
        }
        if key.modifiers.platform {
            modifiers |= servo::Modifiers::META;
        }
        let event = servo::KeyboardEvent::new_without_event(
            if down {
                servo::KeyState::Down
            } else {
                servo::KeyState::Up
            },
            key_value,
            servo::Code::Unidentified,
            servo::Location::Standard,
            modifiers,
            false,
            false,
        );
        if let Some(engine) = &self.engine {
            engine.input(active, servo::InputEvent::Keyboard(event));
        }
    }

    fn resize_engine_content(&mut self, width: f32, height: f32, panes: &[Pane], scale: f32) {
        let physical = (
            (width * scale).round().max(1.0) as u32,
            (height * scale).round().max(1.0) as u32,
        );
        self.content_size = physical;
        let scale_key = (scale * 1000.0).round() as u32;
        if let Some(engine) = &self.engine {
            for pane in panes {
                let size = (
                    (pane.width * scale).round().max(1.0) as u32,
                    (pane.height * scale).round().max(1.0) as u32,
                );
                let key = (size.0, size.1, scale_key);
                if self.pane_sizes.get(&pane.tab) != Some(&key) {
                    self.pane_sizes.insert(pane.tab, key);
                    engine.resize(pane.tab, dpi::PhysicalSize::new(size.0, size.1));
                    engine.set_scale(pane.tab, scale);
                }
            }
            for tab in &self.state.tabs {
                let visible = panes.iter().any(|pane| pane.tab == tab.id);
                engine.set_visible(tab.id, visible);
                if !visible {
                    let hidden_key = (1, 1, scale_key);
                    if self.pane_sizes.get(&tab.id) != Some(&hidden_key) {
                        self.pane_sizes.insert(tab.id, hidden_key);
                        engine.resize(tab.id, dpi::PhysicalSize::new(1, 1));
                    }
                }
            }
        }
    }

    fn layout_panes(&self, width: f32, height: f32) -> Vec<Pane> {
        let Some(active) = self.state.active_tab else {
            return Vec::new();
        };
        let Some(group) = self.state.split_for_tab(active) else {
            return vec![Pane {
                tab: active,
                x: 0.0,
                y: 0.0,
                width,
                height,
            }];
        };
        let tabs: Vec<_> = group
            .tabs
            .iter()
            .copied()
            .filter(|id| self.state.tab(*id).is_some())
            .take(4)
            .collect();
        if tabs.len() < 2 {
            return vec![Pane {
                tab: active,
                x: 0.0,
                y: 0.0,
                width,
                height,
            }];
        }
        let gap = 4.0;
        let mut panes = Vec::new();
        match group.layout {
            SplitLayout::Horizontal => {
                let available = (width - gap * (tabs.len() - 1) as f32).max(1.0);
                let total: f32 = group.ratios.iter().take(tabs.len()).sum();
                let total = if total.is_finite() && total > 0.0 {
                    total
                } else {
                    tabs.len() as f32
                };
                let mut x = 0.0;
                for (index, tab) in tabs.iter().enumerate() {
                    let ratio = group
                        .ratios
                        .get(index)
                        .copied()
                        .unwrap_or(1.0 / tabs.len() as f32);
                    let pane_width = (available * ratio / total).max(1.0);
                    panes.push(Pane {
                        tab: *tab,
                        x,
                        y: 0.0,
                        width: pane_width,
                        height,
                    });
                    x += pane_width + gap;
                }
            }
            SplitLayout::Vertical => {
                let available = (height - gap * (tabs.len() - 1) as f32).max(1.0);
                let total: f32 = group.ratios.iter().take(tabs.len()).sum();
                let total = if total.is_finite() && total > 0.0 {
                    total
                } else {
                    tabs.len() as f32
                };
                let mut y = 0.0;
                for (index, tab) in tabs.iter().enumerate() {
                    let ratio = group
                        .ratios
                        .get(index)
                        .copied()
                        .unwrap_or(1.0 / tabs.len() as f32);
                    let pane_height = (available * ratio / total).max(1.0);
                    panes.push(Pane {
                        tab: *tab,
                        x: 0.0,
                        y,
                        width,
                        height: pane_height,
                    });
                    y += pane_height + gap;
                }
            }
            SplitLayout::Grid => {
                let columns = if tabs.len() > 2 { 2 } else { 1 };
                let rows = tabs.len().div_ceil(columns);
                let weights: Vec<f32> = (0..tabs.len())
                    .map(|index| {
                        group
                            .ratios
                            .get(index)
                            .copied()
                            .filter(|ratio| ratio.is_finite() && *ratio > 0.0)
                            .unwrap_or(1.0 / tabs.len() as f32)
                    })
                    .collect();
                let mut column_weights = vec![0.0; columns];
                let mut row_weights = vec![0.0; rows];
                for (index, weight) in weights.iter().enumerate() {
                    column_weights[index % columns] += weight;
                    row_weights[index / columns] += weight;
                }
                let column_total: f32 = column_weights.iter().sum();
                let row_total: f32 = row_weights.iter().sum();
                let available_w = (width - gap * (columns - 1) as f32).max(1.0);
                let available_h = (height - gap * (rows - 1) as f32).max(1.0);
                let mut column_x = Vec::new();
                let mut column_w = Vec::new();
                let mut x = 0.0;
                for weight in column_weights {
                    let cell_w = (available_w * weight / column_total.max(f32::EPSILON)).max(1.0);
                    column_x.push(x);
                    column_w.push(cell_w);
                    x += cell_w + gap;
                }
                let mut row_y = Vec::new();
                let mut row_h = Vec::new();
                let mut y = 0.0;
                for weight in row_weights {
                    let cell_h = (available_h * weight / row_total.max(f32::EPSILON)).max(1.0);
                    row_y.push(y);
                    row_h.push(cell_h);
                    y += cell_h + gap;
                }
                for (index, tab) in tabs.iter().enumerate() {
                    let column = index % columns;
                    let row = index / columns;
                    panes.push(Pane {
                        tab: *tab,
                        x: column_x[column],
                        y: row_y[row],
                        width: column_w[column],
                        height: row_h[row],
                    });
                }
            }
        }
        panes
    }

    fn web_target(
        &self,
        position: gpui::Point<gpui::Pixels>,
    ) -> Option<(TabId, servo::WebViewPoint)> {
        let (origin_x, origin_y) = self.content_origin();
        let x = f32::from(position.x) - origin_x;
        let y = f32::from(position.y) - origin_y;
        let pane = self
            .panes
            .iter()
            .find(|pane| {
                x >= pane.x && y >= pane.y && x < pane.x + pane.width && y < pane.y + pane.height
            })
            .or(self.panes.first())?;
        Some((
            pane.tab,
            servo::WebViewPoint::Page(euclid::Point2D::new(
                (x - pane.x).max(0.0),
                (y - pane.y).max(0.0),
            )),
        ))
    }

    fn button(
        id: impl Into<gpui::ElementId>,
        icon: IconName,
        tooltip: &'static str,
        disabled: bool,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> IconButton {
        IconButton::new(id, icon)
            .variant(ButtonVariant::Ghost)
            .tooltip(tooltip)
            .disabled(disabled)
            .on_click(on_click)
    }

    fn render_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let can_back = self.state.active_tab.is_some();
        let loading = self
            .state
            .active_tab()
            .is_some_and(|tab| matches!(tab.load, Some(LoadState::Loading)));
        div()
            .h(px(TOOLBAR_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .bg(theme.colors.surface)
            .border_b_1()
            .border_color(theme.colors.border)
            .child(Self::button(
                "back",
                IconName::ArrowLeft,
                "Back",
                !can_back,
                {
                    cx.listener(|this, _, _, cx| {
                        this.active_engine_call(|engine, id| {
                            engine.go_back(id);
                        });
                        cx.notify();
                    })
                },
            ))
            .child(Self::button(
                "forward",
                IconName::ArrowRight,
                "Forward",
                false,
                {
                    cx.listener(|this, _, _, cx| {
                        this.active_engine_call(|engine, id| {
                            engine.go_forward(id);
                        });
                        cx.notify();
                    })
                },
            ))
            .child(Self::button(
                "reload-stop",
                if loading {
                    IconName::X
                } else {
                    IconName::RotateCw
                },
                if loading { "Stop" } else { "Reload" },
                false,
                {
                    cx.listener(move |this, _, _, cx| {
                        if loading {
                            this.active_engine_call(|engine, id| {
                                engine.stop(id);
                            });
                        } else {
                            this.active_engine_call(|engine, id| {
                                engine.reload(id);
                            });
                        }
                        cx.notify();
                    })
                },
            ))
            .child(div().flex_1().child(Input::new(&self.address).clearable()))
            .child(Self::button(
                "bookmark",
                IconName::Star,
                "Bookmark",
                false,
                {
                    cx.listener(|this, _, _, cx| {
                        if let Some(active) = this.state.active_tab {
                            this.state.toggle_bookmark(active);
                        }
                        cx.notify();
                    })
                },
            ))
            .child(Self::button(
                "palette",
                IconName::Command,
                "Command palette",
                false,
                {
                    cx.listener(|this, _, window, cx| {
                        this.show_palette = !this.show_palette;
                        let focus = this.palette_input.read(cx).focus().clone();
                        window.focus(&focus, cx);
                        cx.notify();
                    })
                },
            ))
            .child(Self::button(
                "history",
                IconName::History,
                "History",
                false,
                {
                    cx.listener(|this, _, _, cx| {
                        this.show_history = !this.show_history;
                        this.show_downloads = false;
                        this.show_bookmarks = false;
                        cx.notify();
                    })
                },
            ))
            .child(Self::button(
                "downloads",
                IconName::Download,
                "Downloads",
                false,
                {
                    cx.listener(|this, _, _, cx| {
                        this.show_downloads = !this.show_downloads;
                        this.show_history = false;
                        this.show_bookmarks = false;
                        cx.notify();
                    })
                },
            ))
            .child(Self::button(
                "theme",
                IconName::Moon,
                "Toggle light/dark",
                false,
                { cx.listener(|this, _, _, cx| this.toggle_theme(cx)) },
            ))
            .child(Self::button(
                "settings",
                IconName::Settings,
                "Settings",
                false,
                {
                    cx.listener(|this, _, _, cx| {
                        this.show_settings = !this.show_settings;
                        cx.notify();
                    })
                },
            ))
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let sidebar_owner = cx.entity_id();
        let accent = theme.colors.accent;
        div()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.colors.surface)
            .border_color(theme.colors.border)
            .when(!self.state.settings.sidebar_right, |el| el.border_r_1())
            .when(self.state.settings.sidebar_right, |el| el.border_l_1())
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .px_3()
                    .h(px(52.0))
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Zen Rust"),
                    )
                    .child(Self::button("new-tab", IconName::Plus, "New tab", false, {
                        cx.listener(|this, _, _, cx| this.new_tab("about:blank", false, cx))
                    })),
            )
            .child(
                div()
                    .id("workspace-strip")
                    .px_2()
                    .pb_2()
                    .flex()
                    .gap_1()
                    .items_center()
                    .children(
                        self.state
                            .workspaces
                            .iter()
                            .map(|workspace| {
                                let active = workspace.id == self.state.active_workspace;
                                div()
                                    .id(("workspace", uuid_key(&workspace.id.0)))
                                    .rounded_md()
                                    .px_2()
                                    .py_1()
                                    .text_xs()
                                    .bg(if active {
                                        theme.colors.hover
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .border_1()
                                    .border_color(if active {
                                        theme.colors.accent
                                    } else {
                                        theme.colors.border
                                    })
                                    .drag_over::<BrowserTabDrag>(move |style, drag, _, _| {
                                        if drag.owner == sidebar_owner {
                                            style.border_color(accent)
                                        } else {
                                            style
                                        }
                                    })
                                    .on_drop(cx.listener({
                                        let workspace_id = workspace.id;
                                        move |this, drag: &BrowserTabDrag, _, cx| {
                                            if drag.owner == sidebar_owner {
                                                this.state
                                                    .move_tab_to_workspace(drag.tab, workspace_id);
                                                cx.notify();
                                            }
                                        }
                                    }))
                                    .child(format!("{} {}", workspace.icon, workspace.name))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener({
                                            let id = workspace.id;
                                            move |this, _, _, cx| {
                                                this.state.select_workspace(id);
                                                if let Some(active) = this.state.active_tab {
                                                    this.select_tab(active, cx);
                                                }
                                                cx.notify();
                                            }
                                        }),
                                    )
                            })
                            .collect::<Vec<_>>(),
                    )
                    .child(Self::button(
                        "new-workspace",
                        IconName::Plus,
                        "New workspace",
                        false,
                        {
                            cx.listener(|this, _, _, cx| {
                                let colors =
                                    ["#8b5cf6", "#0ea5e9", "#22c55e", "#f97316", "#ec4899"];
                                let icons = ["◐", "◑", "◒", "◓", "◇"];
                                let index = this.state.workspaces.len();
                                this.state.add_workspace(
                                    format!("Space {}", index + 1),
                                    colors[index % colors.len()],
                                    icons[index % icons.len()],
                                );
                                cx.notify();
                            })
                        },
                    )),
            )
            .child(
                div()
                    .flex_1()
                    .id("tab-list")
                    .overflow_scroll()
                    .px_2()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .children({
                        let owner = sidebar_owner;
                        self.state
                            .ordered_workspace_tabs(self.state.active_workspace)
                            .into_iter()
                            .map(|tab| {
                                let id = tab.id;
                                let active = self.state.active_tab == Some(id);
                                let title = tab.display_title().to_string();
                                let url = tab.url.clone();
                                let pinned = tab.pinned;
                                let essential = tab.essential;
                                let load = tab.load.clone();
                                div()
                                    .id(("tab", uuid_key(&id.0)))
                                    .group("tab-row")
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .rounded_lg()
                                    .px_2()
                                    .py(if pinned { px(1.) } else { px(2.) })
                                    .bg(if active {
                                        theme.colors.hover
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .hover(|el| el.bg(theme.colors.hover.opacity(0.65)))
                                    .border_1()
                                    .border_color(if active {
                                        theme.colors.border_strong
                                    } else {
                                        gpui::transparent_black()
                                    })
                                    .on_drag(BrowserTabDrag { owner, tab: id }, {
                                        let ghost_title = title.clone();
                                        move |_, _, _, cx| {
                                            DragGhost::new(ghost_title.clone().into(), None, cx)
                                        }
                                    })
                                    .drag_over::<BrowserTabDrag>(move |style, drag, _, _| {
                                        if drag.owner == owner {
                                            style.border_color(accent)
                                        } else {
                                            style
                                        }
                                    })
                                    .on_drop(cx.listener(
                                        move |this, drag: &BrowserTabDrag, _, cx| {
                                            if drag.owner == owner && drag.tab != id {
                                                this.state.move_tab_before(drag.tab, id);
                                                cx.notify();
                                            }
                                        },
                                    ))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                                            if event.modifiers.shift {
                                                if this.split_selection.contains(&id) {
                                                    this.split_selection.retain(|item| *item != id);
                                                } else if this.split_selection.len() < 4 {
                                                    this.split_selection.push(id);
                                                }
                                            } else {
                                                this.select_tab(id, cx);
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(
                                        div()
                                            .size(px(16.))
                                            .flex_none()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_xs()
                                            .child(if essential {
                                                "◆"
                                            } else if pinned {
                                                "●"
                                            } else if matches!(load, Some(LoadState::Loading)) {
                                                "…"
                                            } else {
                                                "○"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .flex()
                                            .flex_col()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .child(title),
                                            )
                                            .when(!pinned, |el| {
                                                el.child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(theme.colors.fg_muted)
                                                        .whitespace_nowrap()
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                        .child(url),
                                                )
                                            }),
                                    )
                                    .child(
                                        div()
                                            .invisible()
                                            .group_hover("tab-row", |el| el.visible())
                                            .child(Self::button(
                                                ("close-tab", uuid_key(&id.0)),
                                                IconName::X,
                                                "Close tab",
                                                false,
                                                {
                                                    cx.listener(move |this, _, _, cx| {
                                                        this.close_tab(id);
                                                        cx.notify();
                                                    })
                                                },
                                            )),
                                    )
                            })
                            .collect::<Vec<_>>()
                    }),
            )
            .child(
                div()
                    .p_2()
                    .border_t_1()
                    .border_color(theme.colors.border)
                    .flex()
                    .gap_1()
                    .child(Self::button(
                        "pin",
                        IconName::Pin,
                        "Pin active tab",
                        false,
                        {
                            cx.listener(|this, _, _, cx| {
                                if let Some(active) = this.state.active_tab {
                                    this.state.toggle_pinned(active);
                                }
                                cx.notify();
                            })
                        },
                    ))
                    .child(Self::button(
                        "essential",
                        IconName::Sparkles,
                        "Essential tab",
                        false,
                        {
                            cx.listener(|this, _, _, cx| {
                                if let Some(active) = this.state.active_tab {
                                    this.state.toggle_essential(active);
                                }
                                cx.notify();
                            })
                        },
                    ))
                    .child(Self::button(
                        "split-h",
                        IconName::Columns2,
                        "Split horizontally",
                        false,
                        {
                            cx.listener(|this, _, _, cx| {
                                this.split_active_with_recent(SplitLayout::Horizontal, cx)
                            })
                        },
                    ))
                    .child(Self::button(
                        "split-v",
                        IconName::Rows2,
                        "Split vertically",
                        false,
                        {
                            cx.listener(|this, _, _, cx| {
                                this.split_active_with_recent(SplitLayout::Vertical, cx)
                            })
                        },
                    ))
                    .child(Self::button(
                        "split-grid",
                        IconName::LayoutGrid,
                        "Grid split",
                        false,
                        {
                            cx.listener(|this, _, _, cx| {
                                this.split_active_with_recent(SplitLayout::Grid, cx)
                            })
                        },
                    ))
                    .child(Self::button(
                        "compact",
                        IconName::PanelLeft,
                        "Compact mode",
                        false,
                        { cx.listener(|this, _, _, cx| this.toggle_compact(cx)) },
                    ))
                    .child(Self::button(
                        "bookmarks",
                        IconName::BookOpen,
                        "Bookmarks",
                        false,
                        {
                            cx.listener(|this, _, _, cx| {
                                this.show_bookmarks = !this.show_bookmarks;
                                this.show_history = false;
                                this.show_downloads = false;
                                cx.notify();
                            })
                        },
                    )),
            )
    }

    fn render_web_content(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let (colors, font_family) = {
            let theme = cx.theme();
            (theme.colors.clone(), theme.font_family.clone())
        };
        let viewport = window.viewport_size();
        let (_, _, width, height) = self.content_rect(viewport);
        let panes = self.layout_panes(width, height);
        self.resize_engine_content(width, height, &panes, window.scale_factor());
        self.panes = panes.clone();
        let active = self.state.active_tab;
        let engine_error = self.engine_error.clone();
        let panes_empty = panes.is_empty();
        let split_meta = active
            .and_then(|active| self.state.split_for_tab(active))
            .map(|group| (group.id.clone(), group.layout, group.ratios.clone()));
        let pane_elements: Vec<_> = panes
            .iter()
            .map(|pane| {
                let image = self.frame_cache.get(&pane.tab).cloned();
                let tab = self.state.tab(pane.tab);
                let title = tab
                    .map(|tab| tab.display_title().to_string())
                    .unwrap_or_else(|| "Missing tab".into());
                let load = tab.and_then(|tab| tab.load.clone());
                let is_active = active == Some(pane.tab);
                let body = if let Some(image) = image {
                    div()
                        .size_full()
                        .child(
                            img(ImageSource::Render(image))
                                .id(("web-frame", uuid_key(&pane.tab.0)))
                                .size_full()
                                .object_fit(gpui::ObjectFit::Fill),
                        )
                        .into_any_element()
                } else {
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .flex_col()
                        .gap_2()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(match load {
                                    Some(LoadState::Loading) => format!("Loading {title}"),
                                    Some(LoadState::Failed(error)) => format!("Failed: {error}"),
                                    Some(LoadState::Crashed(error)) => format!("Crashed: {error}"),
                                    _ => engine_error
                                        .clone()
                                        .unwrap_or_else(|| format!("Open a page — {title}")),
                                }),
                        )
                        .into_any_element()
                };
                div()
                    .absolute()
                    .left(px(pane.x))
                    .top(px(pane.y))
                    .w(px(pane.width))
                    .h(px(pane.height))
                    .overflow_hidden()
                    .border_1()
                    .border_color(if is_active {
                        colors.accent
                    } else {
                        colors.border
                    })
                    .bg(colors.surface)
                    .child(body)
                    .into_any_element()
            })
            .collect();
        let owner = cx.entity_id();
        let handle_elements: Vec<_> = split_meta
            .as_ref()
            .map(|(group, layout, ratios)| {
                let mut handles = Vec::new();
                let mut add_handle =
                    |index: usize, partner: usize, pane: &Pane, horizontal: bool| {
                        let drag = SplitDividerDrag {
                            owner,
                            group: group.clone(),
                            horizontal,
                            index,
                            partner,
                            start: ratios.clone(),
                            anchor: Rc::new(Cell::new(None)),
                        };
                        let hit = 8.0;
                        let base = div()
                            .id(("split-divider", handles.len()))
                            .absolute()
                            .on_drag(drag, |_, _, _, cx| cx.new(|_| EmptyView));
                        let element = if horizontal {
                            base.left(px(pane.x + pane.width - hit / 2.0))
                                .top(px(pane.y))
                                .w(px(hit))
                                .h(px(pane.height))
                                .cursor(gpui::CursorStyle::ResizeLeftRight)
                        } else {
                            base.left(px(pane.x))
                                .top(px(pane.y + pane.height - hit / 2.0))
                                .w(px(pane.width))
                                .h(px(hit))
                                .cursor(gpui::CursorStyle::ResizeUpDown)
                        };
                        handles.push(element.into_any_element());
                    };
                match layout {
                    SplitLayout::Horizontal | SplitLayout::Vertical => {
                        let horizontal = *layout == SplitLayout::Horizontal;
                        for (index, pane) in
                            panes.iter().enumerate().take(panes.len().saturating_sub(1))
                        {
                            add_handle(index, index + 1, pane, horizontal);
                        }
                    }
                    SplitLayout::Grid => {
                        let columns = if panes.len() > 2 { 2 } else { 1 };
                        for (index, pane) in panes.iter().enumerate() {
                            if columns > 1
                                && index % columns + 1 < columns
                                && index + 1 < panes.len()
                            {
                                add_handle(index, index + 1, pane, true);
                            }
                            if index + columns < panes.len() {
                                add_handle(index, index + columns, pane, false);
                            }
                        }
                    }
                }
                handles
            })
            .unwrap_or_default();
        div()
            .id("web-content")
            .relative()
            .flex_1()
            .size_full()
            .bg(colors.bg)
            .font_family(font_family)
            .track_focus(&self.web_focus)
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    window.focus(&this.web_focus.clone(), cx);
                    if let Some((target, point)) = this.web_target(event.position) {
                        let glance_click = match this.state.settings.glance_trigger {
                            zen_state::GlanceTrigger::AltClick => event.modifiers.alt,
                            zen_state::GlanceTrigger::CtrlClick => event.modifiers.control,
                            zen_state::GlanceTrigger::ShiftClick => event.modifiers.shift,
                        };
                        if let Some(engine) = &this.engine {
                            if glance_click {
                                engine.shared().set_glance_pending(target);
                            } else {
                                engine.shared().clear_glance_pending(target);
                            }
                        }
                        if this.state.active_tab != Some(target) {
                            this.select_tab(target, cx);
                        }
                        if let Some(engine) = &this.engine {
                            engine.input(
                                target,
                                servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                    servo::MouseButtonAction::Down,
                                    servo::MouseButton::Primary,
                                    point,
                                )),
                            );
                        }
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, _, _| {
                    if let Some((target, point)) = this.web_target(event.position) {
                        this.queue_mouse_input(
                            target,
                            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                servo::MouseButtonAction::Up,
                                servo::MouseButton::Primary,
                                point,
                            )),
                        );
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, _, cx| {
                    if let Some((target, point)) = this.web_target(event.position) {
                        if this.state.active_tab != Some(target) {
                            this.select_tab(target, cx);
                        }
                        if let Some(engine) = &this.engine {
                            engine.input(
                                target,
                                servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                    servo::MouseButtonAction::Down,
                                    servo::MouseButton::Secondary,
                                    point,
                                )),
                            );
                        }
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, event: &MouseUpEvent, _, _| {
                    if let Some((target, point)) = this.web_target(event.position)
                        && let Some(engine) = &this.engine
                    {
                        engine.input(
                            target,
                            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                servo::MouseButtonAction::Up,
                                servo::MouseButton::Secondary,
                                point,
                            )),
                        );
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                if let Some((target, point)) = this.web_target(event.position)
                    && let Some(engine) = &this.engine
                {
                    engine.input(
                        target,
                        servo::InputEvent::MouseMove(servo::MouseMoveEvent::new(point)),
                    );
                }
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, _| {
                let Some((target, point)) = this.web_target(event.position) else {
                    return;
                };
                let (x, y) = match event.delta {
                    ScrollDelta::Pixels(delta) => {
                        (f32::from(delta.x) as f64, f32::from(delta.y) as f64)
                    }
                    ScrollDelta::Lines(delta) => (delta.x as f64 * 48.0, delta.y as f64 * 48.0),
                };
                let mut modifiers = servo::Modifiers::empty();
                if event.modifiers.shift {
                    modifiers |= servo::Modifiers::SHIFT;
                }
                if event.modifiers.control {
                    modifiers |= servo::Modifiers::CONTROL;
                }
                if event.modifiers.alt {
                    modifiers |= servo::Modifiers::ALT;
                }
                if let Some(engine) = &this.engine {
                    engine.input(
                        target,
                        servo::InputEvent::Wheel(servo::WheelEvent::new(
                            servo::WheelDelta {
                                x,
                                y,
                                z: 0.0,
                                mode: servo::WheelMode::DeltaPixel,
                            },
                            point,
                            modifiers,
                        )),
                    );
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                this.forward_key(&event.keystroke, true);
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                this.forward_key(&event.keystroke, false);
            }))
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<SplitDividerDrag>, _, cx| {
                    let drag = event.drag(cx);
                    if drag.owner != cx.entity_id()
                        || drag.index >= drag.start.len()
                        || drag.partner >= drag.start.len()
                    {
                        return;
                    }
                    let (along, extent) = if drag.horizontal {
                        (event.event.position.x, event.bounds.size.width)
                    } else {
                        (event.event.position.y, event.bounds.size.height)
                    };
                    let anchor = match drag.anchor.get() {
                        Some(anchor) => anchor,
                        None => {
                            drag.anchor.set(Some(along));
                            along
                        }
                    };
                    let next = shifted_split_ratios(
                        &drag.start,
                        drag.index,
                        drag.partner,
                        (along - anchor) / extent,
                        80.0 / f32::from(extent).max(1.0),
                    );
                    if this.state.update_split_ratios(&drag.group, next) {
                        cx.notify();
                    }
                }),
            )
            .children(pane_elements)
            .children(handle_elements)
            .when(panes_empty, |el| {
                el.child(
                    div()
                        .size_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .text_sm()
                                .text_color(colors.fg_muted)
                                .child("No open tab"),
                        ),
                )
            })
    }

    fn render_find_bar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .h(px(FIND_HEIGHT))
            .w_full()
            .flex()
            .items_center()
            .gap_2()
            .px_3()
            .bg(theme.colors.surface)
            .border_b_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .w(px(360.))
                    .child(Input::new(&self.find_input).clearable()),
            )
            .child(
                div().text_sm().text_color(theme.colors.fg_muted).child(
                    self.find_matches
                        .map_or("Type to search page text".into(), |count| {
                            format!("{count} matches")
                        }),
                ),
            )
            .child(Self::button(
                "close-find",
                IconName::X,
                "Close find",
                false,
                {
                    cx.listener(|this, _, _, cx| {
                        this.find_visible = false;
                        cx.notify();
                    })
                },
            ))
    }

    fn render_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let mut rows: Vec<(String, String)> = Vec::new();
        let title = if self.show_history {
            rows.extend(
                self.state
                    .history
                    .iter()
                    .rev()
                    .take(100)
                    .map(|entry| (entry.title.clone(), entry.url.clone())),
            );
            "History"
        } else if self.show_downloads {
            rows.extend(self.state.downloads.iter().rev().map(|download| {
                (
                    format!("{:?} — {} bytes", download.state, download.received),
                    download.url.clone(),
                )
            }));
            "Downloads"
        } else {
            rows.extend(
                self.state
                    .bookmarks
                    .iter()
                    .rev()
                    .map(|bookmark| (bookmark.title.clone(), bookmark.url.clone())),
            );
            "Bookmarks"
        };
        let empty_note = if self.show_downloads {
            Some(
                "Downloads are not fake-filled: Servo 0.9 does not implement HTML download attribution or expose a download manager API yet.",
            )
        } else if rows.is_empty() {
            Some("No entries yet")
        } else {
            None
        };
        div()
            .absolute()
            .right(px(12.0))
            .top(px(TOOLBAR_HEIGHT + 8.0))
            .w(px(420.0))
            .max_h(px(560.0))
            .id("library-panel-scroll")
            .overflow_scroll()
            .rounded_xl()
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.overlay)
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                    .child(Self::button(
                        "close-panel",
                        IconName::X,
                        "Close panel",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.show_history = false;
                            this.show_downloads = false;
                            this.show_bookmarks = false;
                            cx.notify();
                        }),
                    )),
            )
            .when_some(empty_note, |el, note| {
                el.child(
                    div()
                        .text_sm()
                        .text_color(theme.colors.fg_muted)
                        .child(note),
                )
            })
            .children(
                rows.into_iter()
                    .enumerate()
                    .map(|(index, (title, url))| {
                        div()
                            .id(("panel-row", index))
                            .p_2()
                            .rounded_md()
                            .hover(|el| el.bg(theme.colors.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener({
                                    let url = url.clone();
                                    move |this, _, _, cx| {
                                        this.navigate_active(&url, cx);
                                        this.show_history = false;
                                        this.show_downloads = false;
                                        this.show_bookmarks = false;
                                    }
                                }),
                            )
                            .child(div().text_sm().child(if title.is_empty() {
                                url.clone()
                            } else {
                                title
                            }))
                            .child(div().text_xs().text_color(theme.colors.fg_muted).child(url))
                    })
                    .collect::<Vec<_>>(),
            )
    }

    fn render_palette(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let query = self.palette_input.read(cx).text().to_string();
        let results = self.state.search_tabs(&query);
        div()
            .absolute()
            .top(px(80.0))
            .left_1_2()
            .ml(px(-300.0))
            .w(px(600.0))
            .rounded_xl()
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.overlay)
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .child(Input::new(&self.palette_input).clearable())
            .children(
                results
                    .into_iter()
                    .take(12)
                    .map(|tab| {
                        let id = tab.id;
                        div()
                            .id(("palette-tab", uuid_key(&id.0)))
                            .p_2()
                            .rounded_md()
                            .hover(|el| el.bg(theme.colors.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.select_tab(id, cx);
                                    this.show_palette = false;
                                }),
                            )
                            .child(div().text_sm().child(tab.display_title().to_string()))
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.colors.fg_muted)
                                    .child(tab.url.clone()),
                            )
                    })
                    .collect::<Vec<_>>(),
            )
            .child(div().text_xs().text_color(theme.colors.fg_muted).child(
                "Enter selects the first result, or navigates/searches when no tab matches.",
            ))
    }

    fn respond_permission(&mut self, allow: bool, cx: &mut Context<Self>) {
        if let Some((tab, feature, request)) = self.permission_request.take() {
            let host = self
                .state
                .tab(tab)
                .and_then(|tab| servo::ServoUrl::parse(&tab.url).ok())
                .and_then(|url| url.host_str().map(str::to_owned))
                .unwrap_or_default();
            if !host.is_empty() {
                self.state.set_permission_decision(
                    &host,
                    &feature,
                    if allow {
                        PermissionDecision::Allow
                    } else {
                        PermissionDecision::Deny
                    },
                );
            }
            if allow {
                request.allow();
                self.status = format!("Permission allowed for {host}: {feature}");
            } else {
                request.deny();
                self.status = format!("Permission denied for {host}: {feature}");
            }
        }
        cx.notify();
    }

    fn render_permission(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let feature = self
            .permission_request
            .as_ref()
            .map(|(_, feature, _)| feature.clone())
            .unwrap_or_default();
        let url = self
            .permission_request
            .as_ref()
            .and_then(|(tab, _, _)| self.state.tab(*tab))
            .map(|tab| tab.url.clone())
            .unwrap_or_default();
        div()
            .absolute()
            .top(px(86.0))
            .left_1_2()
            .ml(px(-240.0))
            .w(px(480.0))
            .rounded_xl()
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.overlay)
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(format!("Allow {feature}?")),
            )
            .child(div().text_sm().text_color(theme.colors.fg_muted).child(url))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .justify_end()
                    .child(
                        ely_core::buttons::Button::new("permission-deny", "Deny").on_click(
                            cx.listener(|this, _, _, cx| this.respond_permission(false, cx)),
                        ),
                    )
                    .child(
                        ely_core::buttons::Button::new("permission-allow", "Allow")
                            .variant(ButtonVariant::Primary)
                            .on_click(
                                cx.listener(|this, _, _, cx| this.respond_permission(true, cx)),
                            ),
                    ),
            )
    }

    fn take_active_control(&mut self) -> Option<servo::EmbedderControl> {
        let active = self.state.active_tab?;
        let controls = self.embedder_controls.get_mut(&active)?;
        if controls.is_empty() {
            None
        } else {
            Some(controls.remove(0))
        }
    }

    fn respond_simple_dialog(&mut self, confirm: bool, cx: &mut Context<Self>) {
        let Some(servo::EmbedderControl::SimpleDialog(dialog)) = self.take_active_control() else {
            return;
        };
        match dialog {
            servo::SimpleDialog::Alert(dialog) => dialog.confirm(),
            servo::SimpleDialog::Confirm(dialog) => {
                if confirm {
                    dialog.confirm()
                } else {
                    dialog.dismiss()
                }
            }
            servo::SimpleDialog::Prompt(mut dialog) => {
                if confirm {
                    let value = self.prompt_input.read(cx).text().to_string();
                    dialog.set_current_value(&value);
                    dialog.confirm();
                } else {
                    dialog.dismiss();
                }
            }
        }
        cx.notify();
    }

    fn dismiss_active_control(&mut self, cx: &mut Context<Self>) {
        if let Some(control) = self.take_active_control() {
            match control {
                servo::EmbedderControl::ContextMenu(menu) => menu.dismiss(),
                servo::EmbedderControl::SimpleDialog(servo::SimpleDialog::Confirm(dialog)) => {
                    dialog.dismiss()
                }
                servo::EmbedderControl::SimpleDialog(servo::SimpleDialog::Prompt(dialog)) => {
                    dialog.dismiss()
                }
                servo::EmbedderControl::SimpleDialog(servo::SimpleDialog::Alert(dialog)) => {
                    dialog.confirm()
                }
                servo::EmbedderControl::FilePicker(picker) => picker.dismiss(),
                servo::EmbedderControl::SelectElement(select) => select.submit(),
                servo::EmbedderControl::ColorPicker(picker) => picker.submit(),
                servo::EmbedderControl::InputMethod(_) | servo::EmbedderControl::Tooltip(_) => {}
            }
        }
        cx.notify();
    }

    fn render_controls(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let active = self.state.active_tab;
        let control = active.and_then(|active| self.embedder_controls.get(&active)?.first());
        let content = match control {
            Some(servo::EmbedderControl::ContextMenu(menu)) => {
                let rows: Vec<_> = menu
                    .items()
                    .iter()
                    .enumerate()
                    .map(|(index, item)| match item {
                        servo::ContextMenuItem::Item {
                            label,
                            action,
                            enabled,
                        } => {
                            let label = label.clone();
                            let action = *action;
                            let enabled = *enabled;
                            div()
                                .id(("context-menu-item", index))
                                .px_3()
                                .py_2()
                                .text_sm()
                                .when(!enabled, |el| el.opacity(0.45))
                                .hover(|el| el.bg(colors.hover))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, _, cx| {
                                        if enabled
                                            && let Some(servo::EmbedderControl::ContextMenu(menu)) =
                                                this.take_active_control()
                                        {
                                            menu.select(action);
                                        }
                                        cx.notify();
                                    }),
                                )
                                .child(label)
                                .into_any_element()
                        }
                        servo::ContextMenuItem::Separator => {
                            div().h(px(1.0)).bg(colors.border).into_any_element()
                        }
                    })
                    .collect();
                div()
                    .flex()
                    .flex_col()
                    .py_1()
                    .children(rows)
                    .into_any_element()
            }
            Some(servo::EmbedderControl::SimpleDialog(dialog)) => {
                let (title, message, prompt, cancel) = match dialog {
                    servo::SimpleDialog::Alert(dialog) => {
                        ("Web page alert", dialog.message().to_string(), false, false)
                    }
                    servo::SimpleDialog::Confirm(dialog) => (
                        "Web page confirm",
                        dialog.message().to_string(),
                        false,
                        true,
                    ),
                    servo::SimpleDialog::Prompt(dialog) => {
                        ("Web page prompt", dialog.message().to_string(), true, true)
                    }
                };
                div()
                    .w(px(430.0))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                    .child(div().text_sm().child(message))
                    .when(prompt, |el| el.child(Input::new(&self.prompt_input)))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .when(cancel, |el| {
                                el.child(
                                    ely_core::buttons::Button::new("dialog-cancel", "Cancel")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.respond_simple_dialog(false, cx)
                                        })),
                                )
                            })
                            .child(
                                ely_core::buttons::Button::new("dialog-ok", "OK")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.respond_simple_dialog(true, cx)
                                    })),
                            ),
                    )
                    .into_any_element()
            }
            Some(servo::EmbedderControl::SelectElement(select)) => {
                let mut rows = Vec::new();
                fn add_option_rows(
                    rows: &mut Vec<gpui::AnyElement>,
                    options: &[servo::SelectElementOptionOrOptgroup],
                    theme_colors: ely_core::theme::Palette,
                    cx: &mut Context<BrowserView>,
                ) {
                    for option in options {
                        match option {
                            servo::SelectElementOptionOrOptgroup::Option(option) => {
                                let id = option.id;
                                let label = option.label.clone();
                                let disabled = option.is_disabled;
                                rows.push(
                                    div()
                                        .id(("select-option", id))
                                        .px_3()
                                        .py_2()
                                        .text_sm()
                                        .when(disabled, |el| el.opacity(0.45))
                                        .hover(|el| el.bg(theme_colors.hover))
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                if !disabled
                                                    && let Some(
                                                        servo::EmbedderControl::SelectElement(
                                                            mut select,
                                                        ),
                                                    ) = this.take_active_control()
                                                {
                                                    select.select(vec![id]);
                                                    select.submit();
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .child(label)
                                        .into_any_element(),
                                );
                            }
                            servo::SelectElementOptionOrOptgroup::Optgroup { label, options } => {
                                rows.push(
                                    div()
                                        .px_3()
                                        .py_1()
                                        .text_xs()
                                        .text_color(theme_colors.fg_muted)
                                        .child(label.clone())
                                        .into_any_element(),
                                );
                                let nested: Vec<_> = options
                                    .iter()
                                    .cloned()
                                    .map(servo::SelectElementOptionOrOptgroup::Option)
                                    .collect();
                                add_option_rows(rows, &nested, theme_colors.clone(), cx);
                            }
                        }
                    }
                }
                add_option_rows(&mut rows, select.options(), colors.clone(), cx);
                div()
                    .w(px(360.0))
                    .flex()
                    .flex_col()
                    .py_1()
                    .children(rows)
                    .into_any_element()
            }
            Some(servo::EmbedderControl::ColorPicker(picker)) => {
                let current = picker.current_color();
                div()
                    .w(px(360.0))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Choose color"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.fg_muted)
                            .child(current.map_or("No initial color".into(), |color| {
                                format!(
                                    "Current: #{:02x}{:02x}{:02x}",
                                    color.red, color.green, color.blue
                                )
                            })),
                    )
                    .child(
                        div().flex().gap_2().children(
                            [
                                (
                                    "Black",
                                    servo::RgbColor {
                                        red: 0,
                                        green: 0,
                                        blue: 0,
                                    },
                                ),
                                (
                                    "Red",
                                    servo::RgbColor {
                                        red: 220,
                                        green: 32,
                                        blue: 32,
                                    },
                                ),
                                (
                                    "Green",
                                    servo::RgbColor {
                                        red: 32,
                                        green: 150,
                                        blue: 64,
                                    },
                                ),
                                (
                                    "Blue",
                                    servo::RgbColor {
                                        red: 48,
                                        green: 96,
                                        blue: 220,
                                    },
                                ),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(index, (label, color))| {
                                div()
                                    .id(("color-choice", index))
                                    .px_3()
                                    .py_2()
                                    .rounded_md()
                                    .border_1()
                                    .border_color(colors.border)
                                    .text_sm()
                                    .hover(|el| el.bg(colors.hover))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            if let Some(servo::EmbedderControl::ColorPicker(
                                                mut picker,
                                            )) = this.take_active_control()
                                            {
                                                picker.select(Some(color));
                                                picker.submit();
                                            }
                                            cx.notify();
                                        }),
                                    )
                                    .child(label)
                                    .into_any_element()
                            })
                            .collect::<Vec<_>>(),
                        ),
                    )
                    .into_any_element()
            }
            Some(servo::EmbedderControl::FilePicker(picker)) => div()
                .w(px(430.0))
                .p_4()
                .flex()
                .flex_col()
                .gap_3()
                .child(
                    div()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .child("Choose file"),
                )
                .child(div().text_sm().text_color(colors.fg_muted).child(format!(
                    "{} selection requested by web content",
                    if picker.select_directory() {
                        "Directory"
                    } else {
                        "File"
                    }
                )))
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .justify_end()
                        .child(
                            ely_core::buttons::Button::new("file-cancel", "Cancel").on_click(
                                cx.listener(|this, _, _, cx| this.dismiss_active_control(cx)),
                            ),
                        )
                        .child(
                            ely_core::buttons::Button::new("file-open", "Open file picker")
                                .variant(ButtonVariant::Primary)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    let Some(servo::EmbedderControl::FilePicker(mut picker)) =
                                        this.take_active_control()
                                    else {
                                        return;
                                    };
                                    let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
                                        files: !picker.select_directory(),
                                        directories: picker.select_directory(),
                                        multiple: picker.allow_select_multiple(),
                                        prompt: Some("Choose file for web page".into()),
                                    });
                                    cx.spawn(async move |_, _| match receiver.await {
                                        Ok(Ok(Some(paths))) if !paths.is_empty() => {
                                            picker.select(&paths);
                                            picker.submit();
                                        }
                                        _ => picker.dismiss(),
                                    })
                                    .detach();
                                })),
                        ),
                )
                .into_any_element(),
            Some(servo::EmbedderControl::InputMethod(_))
            | Some(servo::EmbedderControl::Tooltip(_))
            | None => div().into_any_element(),
        };
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .rounded_xl()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.overlay)
                    .shadow_lg()
                    .child(content),
            )
    }

    fn render_glance(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let width = 900.0_f32;
        let height = 620.0_f32;
        let origin_x = (f32::from(window.viewport_size().width) - width) / 2.0;
        let origin_y = 72.0_f32;
        let glance = self._glance;
        let image = glance.and_then(|id| self.frame_cache.get(&id).cloned());
        div().absolute().inset_0().occlude().child(
            div()
                .absolute()
                .left(px(origin_x))
                .top(px(origin_y))
                .w(px(width))
                .h(px(height + 34.0))
                .rounded_xl()
                .border_1()
                .border_color(theme.colors.border)
                .bg(theme.colors.overlay)
                .shadow_lg()
                .overflow_hidden()
                .flex()
                .flex_col()
                .child(
                    div()
                        .h(px(34.0))
                        .px_2()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_sm()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child("Glance"),
                        )
                        .child(Self::button(
                            "close-glance",
                            IconName::X,
                            "Close glance",
                            false,
                            cx.listener(|this, _, _, cx| {
                                if let Some(id) = this._glance.take()
                                    && let Some(engine) = this.engine.as_mut()
                                {
                                    engine.close_tab(id);
                                }
                                cx.notify();
                            }),
                        )),
                )
                .child(
                    div()
                        .id("glance-content")
                        .w(px(width))
                        .h(px(height))
                        .bg(theme.colors.bg)
                        .when_some(image, |el, image| {
                            el.child(
                                img(ImageSource::Render(image))
                                    .size_full()
                                    .object_fit(gpui::ObjectFit::Fill),
                            )
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseDownEvent, _, _| {
                                if let Some(id) = glance
                                    && let Some(engine) = &this.engine
                                {
                                    let point = servo::WebViewPoint::Page(euclid::Point2D::new(
                                        f32::from(event.position.x) - origin_x,
                                        f32::from(event.position.y) - origin_y - 34.0,
                                    ));
                                    engine.input(
                                        id,
                                        servo::InputEvent::MouseButton(
                                            servo::MouseButtonEvent::new(
                                                servo::MouseButtonAction::Down,
                                                servo::MouseButton::Primary,
                                                point,
                                            ),
                                        ),
                                    );
                                }
                            }),
                        )
                        .on_mouse_up(
                            MouseButton::Left,
                            cx.listener(move |this, event: &MouseUpEvent, _, _| {
                                if let Some(id) = glance
                                    && let Some(engine) = &this.engine
                                {
                                    let point = servo::WebViewPoint::Page(euclid::Point2D::new(
                                        f32::from(event.position.x) - origin_x,
                                        f32::from(event.position.y) - origin_y - 34.0,
                                    ));
                                    engine.input(
                                        id,
                                        servo::InputEvent::MouseButton(
                                            servo::MouseButtonEvent::new(
                                                servo::MouseButtonAction::Up,
                                                servo::MouseButton::Primary,
                                                point,
                                            ),
                                        ),
                                    );
                                }
                            }),
                        ),
                ),
        )
    }

    fn render_address_suggestions(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let query = self.address_query.trim().to_lowercase();
        let focused = self.address.read(cx).focus().is_focused(window);
        let mut rows = Vec::new();
        if focused && query.len() >= 2 {
            let mut matches: Vec<(String, String)> = Vec::new();
            for bookmark in self.state.bookmarks.iter().rev() {
                if bookmark.title.to_lowercase().contains(&query)
                    || bookmark.url.to_lowercase().contains(&query)
                {
                    matches.push((bookmark.title.clone(), bookmark.url.clone()));
                }
            }
            for entry in self.state.history.iter().rev() {
                if entry.title.to_lowercase().contains(&query)
                    || entry.url.to_lowercase().contains(&query)
                {
                    matches.push((entry.title.clone(), entry.url.clone()));
                }
            }
            matches.sort_by_key(|(_, url)| !url.starts_with("https://"));
            matches.dedup_by(|a, b| a.1 == b.1);
            for (index, (title, url)) in matches.into_iter().take(6).enumerate() {
                let selected_url = url.clone();
                rows.push(
                    div()
                        .id(("address-suggestion", index))
                        .px_3()
                        .py_2()
                        .flex()
                        .flex_col()
                        .hover(|el| el.bg(theme.colors.hover))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, _, cx| {
                                this.address.update(cx, |input, cx| {
                                    input.set_text(selected_url.clone(), cx)
                                });
                                this.address_query.clear();
                                this.navigate_active(&selected_url, cx);
                            }),
                        )
                        .child(div().text_sm().child(title))
                        .child(div().text_xs().text_color(theme.colors.fg_muted).child(url))
                        .into_any_element(),
                );
            }
        }
        let x = if self.sidebar_visible() && !self.state.settings.sidebar_right {
            SIDEBAR_WIDTH + 170.0
        } else {
            170.0
        };
        div()
            .absolute()
            .left(px(x))
            .top(px(TOOLBAR_HEIGHT + 2.0))
            .w(px(620.0))
            .rounded_lg()
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.overlay)
            .shadow_lg()
            .py_1()
            .occlude()
            .children(rows)
    }

    fn render_notifications(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let items: Vec<_> = self
            .web_notifications
            .iter()
            .enumerate()
            .map(|(index, (title, body))| {
                div()
                    .w(px(360.0))
                    .rounded_lg()
                    .border_1()
                    .border_color(theme.colors.border)
                    .bg(theme.colors.overlay)
                    .shadow_lg()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child(title.clone()),
                            )
                            .child(Self::button(
                                ("dismiss-notification", index),
                                IconName::X,
                                "Dismiss notification",
                                false,
                                {
                                    cx.listener(move |this, _, _, cx| {
                                        if index < this.web_notifications.len() {
                                            this.web_notifications.remove(index);
                                        }
                                        cx.notify();
                                    })
                                },
                            )),
                    )
                    .when(!body.is_empty(), |el| {
                        el.child(
                            div()
                                .text_sm()
                                .text_color(theme.colors.fg_muted)
                                .child(body.clone()),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        div()
            .absolute()
            .top(px(64.0))
            .right(px(16.0))
            .flex()
            .flex_col()
            .gap_2()
            .occlude()
            .children(items)
    }

    fn render_settings(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let settings = self.state.settings.clone();
        div()
            .absolute()
            .right(px(16.0))
            .bottom(px(16.0))
            .w(px(420.0))
            .rounded_xl()
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.overlay)
            .shadow_lg()
            .p_4()
            .flex()
            .flex_col()
            .gap_3()
            .child(div().flex().justify_between().items_center().child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Settings")).child(
                Self::button("close-settings", IconName::X, "Close settings", false, cx.listener(|this, _, _, cx| {
                    this.show_settings = false;
                    cx.notify();
                }))
            ))
            .child(div().text_sm().child(format!("Theme: {:?}; compact: {:?}", settings.theme, settings.compact)))
            .child(div().text_sm().child(format!("Search engine: {}", settings.search_engine)))
            .child(div().text_sm().child(format!(
                "Permissions ask before use; {} per-site decisions are stored.",
                settings.permission_overrides.len()
            )))
            .child(div().text_sm().text_color(theme.colors.warning).child("Experimental engine security: content runs in separate processes by default; Servo Linux sandbox is opt-in and currently unstable here. Not production-certified."))
            .child(div().flex().gap_2().children([
                ely_core::buttons::Button::new("clear-data", "Clear data").on_click(cx.listener(|this, _, _, cx| {
                    if let Some(engine) = &this.engine {
                        engine.clear_site_data();
                    }
                    if let Err(error) = this.profile.clear_profile_data() {
                        this.status = format!("Clear data failed: {error:#}");
                    } else {
                        this.state.history.clear();
                        this.state.bookmarks.clear();
                        this.status = "Profile data cleared".into();
                    }
                    cx.notify();
                })).into_any_element(),
                ely_core::buttons::Button::new("export-data", "Export data").on_click(cx.listener(|this, _, _, cx| {
                    let destination = this.profile.export_path();
                    match this.profile.export_user_data(&this.state, &destination) {
                        Ok(()) => this.status = format!("Exported to {}", destination.display()),
                        Err(error) => this.status = format!("Export failed: {error:#}"),
                    }
                    cx.notify();
                })).into_any_element(),
                ely_core::buttons::Button::new("clear-site-data", "Clear site data").on_click(cx.listener(|this, _, _, cx| {
                    let cleared = this.state.active_tab().map(|tab| tab.url.clone()).is_some_and(|url| {
                        this.engine.as_ref().is_some_and(|engine| engine.clear_site_data_for_url(&url))
                    });
                    this.status = if cleared { "Active site cookies/storage cleared".into() } else { "No active HTTP site data to clear".into() };
                    cx.notify();
                })).into_any_element(),
            ]))
            .child(div().flex().gap_2().children([
                ely_core::buttons::Button::new("reset-permissions", "Reset permissions").on_click(cx.listener(|this, _, _, cx| {
                    this.state.settings.permission_overrides.clear();
                    this.status = "Per-site permission decisions reset".into();
                    cx.notify();
                })).into_any_element(),
                ely_core::buttons::Button::new("cycle-compact", "Cycle compact").on_click(cx.listener(|this, _, _, cx| this.toggle_compact(cx))).into_any_element(),
            ]))
    }
}

impl Focusable for BrowserView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.web_focus.clone()
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (colors, font_family) = {
            let theme = cx.theme();
            (theme.colors.clone(), theme.font_family.clone())
        };
        let toolbar_visible = self.toolbar_visible();
        let sidebar_visible = self.sidebar_visible();
        let sidebar_right = self.state.settings.sidebar_right;
        let content = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .when(sidebar_visible && !sidebar_right, |el| {
                el.child(self.render_sidebar(cx))
            })
            .child(self.render_web_content(window, cx))
            .when(sidebar_visible && sidebar_right, |el| {
                el.child(self.render_sidebar(cx))
            });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.bg)
            .text_color(colors.fg)
            .font_family(font_family)
            .key_context("ZenBrowser")
            .track_focus(&self.web_focus)
            .on_action(
                cx.listener(|this, _: &NewTab, _, cx| this.new_tab("about:blank", false, cx)),
            )
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if let Some(active) = this.state.active_tab {
                    this.close_tab(active);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ReopenTab, _, cx| this.reopen_tab(cx)))
            .on_action(
                cx.listener(|this, _: &FocusAddress, window, cx| this.focus_address(window, cx)),
            )
            .on_action(cx.listener(|this, _: &Reload, _, cx| {
                this.active_engine_call(|engine, id| {
                    engine.reload(id);
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Stop, _, cx| {
                this.active_engine_call(|engine, id| {
                    engine.stop(id);
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| {
                this.active_engine_call(|engine, id| {
                    engine.go_back(id);
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| {
                this.active_engine_call(|engine, id| {
                    engine.go_forward(id);
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &NextTab, _, cx| this.step_tab(1, cx)))
            .on_action(cx.listener(|this, _: &PreviousTab, _, cx| this.step_tab(-1, cx)))
            .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                this.show_palette = !this.show_palette;
                if this.show_palette {
                    let focus = this.palette_input.read(cx).focus().clone();
                    window.focus(&focus, cx);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleCompact, _, cx| this.toggle_compact(cx)))
            .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| this.toggle_theme(cx)))
            .on_action(cx.listener(|this, _: &ToggleBookmark, _, cx| {
                if let Some(active) = this.state.active_tab {
                    this.state.toggle_bookmark(active);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowHistory, _, cx| {
                this.show_history = !this.show_history;
                this.show_downloads = false;
                this.show_bookmarks = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ShowDownloads, _, cx| {
                this.show_downloads = !this.show_downloads;
                this.show_history = false;
                this.show_bookmarks = false;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &FindInPage, window, cx| {
                this.find_visible = true;
                let focus = this.find_input.read(cx).focus().clone();
                window.focus(&focus, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(0.1, false, cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(-0.1, false, cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom(0.0, true, cx)))
            .on_action(cx.listener(|this, _: &SplitHorizontal, _, cx| {
                this.split_active_with_recent(SplitLayout::Horizontal, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitVertical, _, cx| {
                this.split_active_with_recent(SplitLayout::Vertical, cx)
            }))
            .on_action(cx.listener(|this, _: &SplitGrid, _, cx| {
                this.split_active_with_recent(SplitLayout::Grid, cx)
            }))
            .on_action(cx.listener(|this, _: &Unsplit, _, cx| this.unsplit_active(cx)))
            .on_action(cx.listener(|this, _: &CloseOverlays, window, cx| {
                let had_overlay = this.show_palette
                    || this.show_history
                    || this.show_downloads
                    || this.show_bookmarks
                    || this.show_settings
                    || this.find_visible;
                this.show_palette = false;
                this.show_history = false;
                this.show_downloads = false;
                this.show_bookmarks = false;
                this.show_settings = false;
                this.find_visible = false;
                if had_overlay {
                    window.focus(&this.web_focus.clone(), cx);
                }
                cx.notify();
            }))
            .when(toolbar_visible, |el| el.child(self.render_toolbar(cx)))
            .when(self.find_visible, |el| el.child(self.render_find_bar(cx)))
            .child(content)
            .child(
                div()
                    .h(px(22.))
                    .w_full()
                    .px_2()
                    .flex()
                    .items_center()
                    .text_xs()
                    .text_color(colors.fg_muted)
                    .bg(colors.surface)
                    .child(self.status.clone()),
            )
            .when(
                self.show_history || self.show_downloads || self.show_bookmarks,
                |el| el.child(self.render_panel(cx)),
            )
            .when(self.show_palette, |el| el.child(self.render_palette(cx)))
            .when(self.show_settings, |el| el.child(self.render_settings(cx)))
            .when(self.permission_request.is_some(), |el| {
                el.child(self.render_permission(cx))
            })
            .when(
                self.state
                    .active_tab
                    .and_then(|active| self.embedder_controls.get(&active))
                    .is_some_and(|controls| !controls.is_empty()),
                |el| el.child(self.render_controls(cx)),
            )
            .when(self._glance.is_some(), |el| {
                el.child(self.render_glance(window, cx))
            })
            .when(!self.address_query.is_empty(), |el| {
                el.child(self.render_address_suggestions(window, cx))
            })
            .when(!self.web_notifications.is_empty(), |el| {
                el.child(self.render_notifications(cx))
            })
    }
}

fn uuid_key(uuid: &uuid::Uuid) -> u64 {
    u64::from_le_bytes(uuid.as_bytes()[..8].try_into().unwrap_or_default())
}

fn render_image(mut rgba: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    let buffer = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(
        rgba.width(),
        rgba.height(),
        rgba.into_raw(),
    )
    .unwrap_or_else(|| image::ImageBuffer::new(1, 1));
    Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(buffer), 1)))
}

pub fn bind_keys(cx: &mut App) {
    use gpui::KeyBinding;
    cx.bind_keys([
        KeyBinding::new("ctrl-t", NewTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-w", CloseTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-t", ReopenTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-l", FocusAddress, Some("ZenBrowser")),
        KeyBinding::new("ctrl-r", Reload, Some("ZenBrowser")),
        KeyBinding::new("ctrl-.", Stop, Some("ZenBrowser")),
        KeyBinding::new("alt-left", GoBack, Some("ZenBrowser")),
        KeyBinding::new("alt-right", GoForward, Some("ZenBrowser")),
        KeyBinding::new("ctrl-tab", NextTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-p", CommandPalette, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-c", ToggleCompact, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-d", ToggleTheme, Some("ZenBrowser")),
        KeyBinding::new("ctrl-d", ToggleBookmark, Some("ZenBrowser")),
        KeyBinding::new("ctrl-h", ShowHistory, Some("ZenBrowser")),
        KeyBinding::new("ctrl-j", ShowDownloads, Some("ZenBrowser")),
        KeyBinding::new("ctrl-f", FindInPage, Some("ZenBrowser")),
        KeyBinding::new("ctrl-=", ZoomIn, Some("ZenBrowser")),
        KeyBinding::new("ctrl--", ZoomOut, Some("ZenBrowser")),
        KeyBinding::new("ctrl-0", ZoomReset, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-h", SplitHorizontal, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-v", SplitVertical, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-g", SplitGrid, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-u", Unsplit, Some("ZenBrowser")),
        KeyBinding::new("escape", CloseOverlays, Some("ZenBrowser")),
    ]);
}

pub fn wake_channel() -> (
    futures::channel::mpsc::UnboundedSender<()>,
    UnboundedReceiver<()>,
) {
    unbounded()
}

#[cfg(test)]
mod tests {
    use super::shifted_split_ratios;

    #[test]
    fn split_ratio_pair_preserves_sum_and_floor() {
        let next = shifted_split_ratios(&[0.25, 0.25, 0.25, 0.25], 0, 2, 0.1, 0.05);
        assert!((next[0] - 0.35).abs() < 0.0001);
        assert!((next[2] - 0.15).abs() < 0.0001);
        assert!((next.iter().sum::<f32>() - 1.0).abs() < 0.0001);
        let clamped = shifted_split_ratios(&[0.25, 0.25], 0, 1, 1.0, 0.1);
        assert!((clamped[0] - 0.4).abs() < 0.0001);
        assert!((clamped[1] - 0.1).abs() < 0.0001);
    }
}
