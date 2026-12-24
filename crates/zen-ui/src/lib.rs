//! Native GPUI browser chrome.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use ely_core::buttons::{ButtonVariant, IconButton};
use ely_core::forms::{Input, InputEvent, TextInput};
use ely_core::primitives::IconName;
use ely_core::theme::{ActiveTheme, Mode, Theme};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::{
    App, ClickEvent, Context, Entity, FocusHandle, Focusable, ImageSource, KeyDownEvent,
    KeyUpEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, RenderImage,
    ScrollDelta, ScrollEvent, Subscription, Window, actions, div, img, prelude::*, px,
};
use image::Frame;
use smallvec::SmallVec;
use zen_engine::{
    EngineConfig, EngineEvent, EngineLoadStatus, EngineRuntime, servo,
};
use zen_profiles::Profile;
use zen_state::{
    BrowserState, CompactMode, LoadState, SplitLayout, TabId, ThemeMode, normalize_url_or_search,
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
    ]
);

pub const SIDEBAR_WIDTH: f32 = 280.0;
pub const TOOLBAR_HEIGHT: f32 = 56.0;
pub const FIND_HEIGHT: f32 = 40.0;

pub struct BrowserView {
    profile: Profile,
    state: BrowserState,
    engine: Option<EngineRuntime>,
    engine_error: Option<String>,
    address: Entity<TextInput>,
    palette_input: Entity<TextInput>,
    find_input: Entity<TextInput>,
    web_focus: FocusHandle,
    frame_cache: HashMap<TabId, Arc<RenderImage>>,
    show_palette: bool,
    show_history: bool,
    show_downloads: bool,
    show_bookmarks: bool,
    show_settings: bool,
    find_visible: bool,
    find_matches: Option<usize>,
    status: String,
    content_size: (u32, u32),
    _glance: Option<TabId>,
    split_selection: Vec<TabId>,
    _subscriptions: Vec<Subscription>,
}

impl BrowserView {
    pub fn new(
        profile: Profile,
        mut state: BrowserState,
        private: bool,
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
            config_dir: profile.prepare_engine_dir().unwrap_or_else(|_| profile.root.join("engine")),
            temporary_storage: private,
            ..EngineConfig::default()
        };
        if std::env::var("ZEN_DISABLE_MULTIPROCESS").is_ok() {
            config.multiprocess = false;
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
            Some("Servo engine failed to initialize; browser chrome is running without web content".into())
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
                cx.background_executor().timer(Duration::from_millis(33)).await;
                if this.update(cx, |view, cx| view.pump_engine(cx)).is_err() {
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
        let mut subscriptions = Vec::new();
        subscriptions.push(cx.subscribe(&address, |this, input, event: &InputEvent, cx| {
            if *event == InputEvent::Submit {
                let text = input.read(cx).text().to_string();
                this.navigate_active(&text, cx);
            }
        }));
        subscriptions.push(cx.subscribe(&find_input, |this, input, event: &InputEvent, cx| {
            if *event == InputEvent::Changed || *event == InputEvent::Submit {
                let query = input.read(cx).text().to_string();
                this.find_in_page(&query);
            }
        }));
        subscriptions.push(cx.subscribe(&palette_input, |this, input, event: &InputEvent, cx| {
            if *event == InputEvent::Submit {
                let query = input.read(cx).text().to_string();
                this.execute_palette_query(&query, cx);
            }
        }));
        subscriptions.push(cx.on_release(|this, _| this.save_session()));

        let mut view = Self {
            profile,
            state,
            engine,
            engine_error,
            address,
            palette_input,
            find_input,
            web_focus: cx.focus_handle().tab_stop(true),
            frame_cache: HashMap::new(),
            show_palette: false,
            show_history: false,
            show_downloads: false,
            show_bookmarks: false,
            show_settings: false,
            find_visible: false,
            find_matches: None,
            status: String::new(),
            content_size: (1024, 768),
            _glance: None,
            split_selection: Vec::new(),
            _subscriptions: subscriptions,
        };
        if let Some(active) = view.state.active_tab {
            let url = view.state.tab(active).map(|tab| tab.url.clone()).unwrap_or_else(|| "about:blank".into());
            view.create_engine_tab(active, &url);
        }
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

    fn pump_engine(&mut self, cx: &mut Context<Self>) {
        let shared = {
            let Some(engine) = &mut self.engine else { return };
            engine.spin();
            engine.shared()
        };
        let events = shared.drain_events();
        let mut changed = !events.is_empty();
        for event in events {
            self.handle_engine_event(event, cx);
        }
        if let Some(active) = self.state.active_tab {
            if let Some(frame) = shared.frame(active) {
                let old = self.frame_cache.get(&active).map(|image| image.id);
                let render = render_image(frame);
                if old != Some(render.id) {
                    self.frame_cache.insert(active, render);
                    changed = true;
                }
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
                    self.address.update(cx, |input, cx| input.set_text(url.clone(), cx));
                }
                if !matches!(url.as_str(), "about:blank" | "about:srcdoc") {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |time| time.as_secs() as i64);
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
                        EngineLoadStatus::Started | EngineLoadStatus::HeadParsed => LoadState::Loading,
                        EngineLoadStatus::Complete | EngineLoadStatus::Stopped => LoadState::Complete,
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
            EngineEvent::PermissionRequested { feature, .. } => {
                self.status = format!("Permission requested and denied by default: {feature}");
            }
            EngineEvent::EmbedderControlShown { description, .. } => {
                self.status = format!("Web control opened: {description}");
            }
            EngineEvent::StatusChanged { status, .. } => {
                self.status = status.unwrap_or_default();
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
        let Some(engine) = &mut self.engine else { return };
        let (width, height) = self.content_size;
        if engine.tab(id).is_none()
            && let Err(error) = engine.create_tab(id, url, dpi::PhysicalSize::new(width.max(1), height.max(1)), 1.0)
        {
            log::error!("creating engine tab failed: {error:#}");
            self.status = "Could not create web view".into();
        }
    }

    fn navigate_active(&mut self, input: &str, cx: &mut Context<Self>) {
        let url = normalize_url_or_search(input, &self.state.settings.search_engine);
        if let Some(active) = self.state.active_tab {
            if self.engine.as_ref().is_some_and(|engine| engine.tab(active).is_some()) {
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
            let url = self.state.tab(active).map(|tab| tab.url.clone()).unwrap_or_else(|| "about:blank".into());
            self.create_engine_tab(active, &url);
        }
    }

    fn reopen_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.state.reopen_closed_tab() {
            let url = self.state.tab(id).map(|tab| tab.url.clone()).unwrap_or_else(|| "about:blank".into());
            self.create_engine_tab(id, &url);
            cx.notify();
        }
    }

    fn select_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        if self.state.select_tab(id) {
            let url = self.state.tab(id).map(|tab| tab.url.clone()).unwrap_or_else(|| "about:blank".into());
            self.create_engine_tab(id, &url);
            self.address.update(cx, |input, cx| input.set_text(url, cx));
            if let Some(engine) = &self.engine {
                for tab in self.state.tabs.iter().filter(|tab| tab.workspace == self.state.active_workspace) {
                    engine.set_focused(tab.id, tab.id == id);
                }
            }
            cx.notify();
        }
    }

    fn step_tab(&mut self, direction: isize, cx: &mut Context<Self>) {
        let tabs: Vec<_> = self.state.ordered_workspace_tabs(self.state.active_workspace).into_iter().map(|tab| tab.id).collect();
        if tabs.is_empty() {
            return;
        }
        let current = self.state.active_tab.and_then(|active| tabs.iter().position(|id| *id == active)).unwrap_or(0) as isize;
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
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let dark = !cx.theme().is_dark();
        Theme::set_mode_now(if dark { Mode::Dark } else { Mode::Light }, cx);
        self.state.settings.theme = if dark { ThemeMode::Dark } else { ThemeMode::Light };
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
            let zoom = if reset { 1.0 } else { self.state.tab(active).map_or(1.0, |tab| tab.zoom) + delta }.clamp(0.3, 5.0);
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
        if query.trim().is_empty() {
            return;
        }
        let escaped = query.replace('\\', "\\\\").replace('\'', "\\'");
        let script = format!(
            "(() => {{ window.__zenFindCount = (document.body?.innerText || '').toLowerCase().split('{}').length - 1; window.__zenFindCount }})()",
            escaped.to_lowercase()
        );
        self.active_engine_call(|engine, id| {
            let query = query.to_string();
            engine.evaluate(id, script, move |result| {
                log::info!("find in page query len {} completed: {:?}", query.len(), result.is_ok());
            });
        });
        self.find_matches = Some(0);
    }

    fn execute_palette_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let query_lower = query.to_lowercase();
        if let Some(tab) = self.state.search_tabs(query).first().copied().map(|tab| tab.id) {
            self.select_tab(tab, cx);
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
        let tabs: Vec<_> = self.state.ordered_workspace_tabs(self.state.active_workspace).into_iter().map(|tab| tab.id).collect();
        if tabs.len() < 2 {
            self.status = "Split view needs at least two tabs".into();
            cx.notify();
            return;
        }
        let count = if layout == SplitLayout::Grid { tabs.len().min(4) } else { 2 };
        let selected = tabs[..count].to_vec();
        if self.state.split_tabs(selected, layout).is_some() {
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
        !matches!(self.state.settings.compact, CompactMode::HideSidebar | CompactMode::HideBoth)
    }

    fn toolbar_visible(&self) -> bool {
        !matches!(self.state.settings.compact, CompactMode::HideToolbar | CompactMode::HideBoth)
    }

    fn content_origin(&self) -> (f32, f32) {
        let x = if self.sidebar_visible() && !self.state.settings.sidebar_right { SIDEBAR_WIDTH } else { 0.0 };
        let y = if self.toolbar_visible() { TOOLBAR_HEIGHT } else { 0.0 } + if self.find_visible { FIND_HEIGHT } else { 0.0 };
        (x, y)
    }

    fn content_rect(&self, viewport: gpui::Size<gpui::Pixels>) -> (f32, f32, f32, f32) {
        let (x, y) = self.content_origin();
        let sidebar = if self.sidebar_visible() { SIDEBAR_WIDTH } else { 0.0 };
        let width = (f32::from(viewport.width) - sidebar).max(1.0);
        let height = (f32::from(viewport.height) - y).max(1.0);
        (x, y, width, height)
    }

    fn web_point(&self, position: gpui::Point<gpui::Pixels>) -> servo::WebViewPoint {
        let (x, y) = self.content_origin();
        servo::WebViewPoint::Page(euclid::Point2D::new((f32::from(position.x) - x).max(0.0), (f32::from(position.y) - y).max(0.0)))
    }

    fn forward_key(&self, key: &gpui::Keystroke, down: bool) {
        let Some(active) = self.state.active_tab else { return };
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
            mapped.parse::<servo::Key>().unwrap_or_else(|_| servo::Key::Character(mapped.into()))
        };
        let mut modifiers = servo::Modifiers::empty();
        if key.modifiers.control { modifiers |= servo::Modifiers::CONTROL; }
        if key.modifiers.alt { modifiers |= servo::Modifiers::ALT; }
        if key.modifiers.shift { modifiers |= servo::Modifiers::SHIFT; }
        if key.modifiers.platform { modifiers |= servo::Modifiers::META; }
        let event = servo::KeyboardEvent::new_without_event(
            if down { servo::KeyState::Down } else { servo::KeyState::Up },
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

    fn resize_engine_content(&mut self, width: f32, height: f32, scale: f32) {
        let physical = ((width * scale).round().max(1.0) as u32, (height * scale).round().max(1.0) as u32);
        if self.content_size == physical {
            return;
        }
        self.content_size = physical;
        if let Some(engine) = &self.engine {
            for tab in &self.state.tabs {
                engine.resize(tab.id, dpi::PhysicalSize::new(physical.0, physical.1));
                engine.set_scale(tab.id, scale);
            }
        }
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
        let loading = self.state.active_tab().is_some_and(|tab| matches!(tab.load, Some(LoadState::Loading)));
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
            .child(Self::button("back", IconName::ArrowLeft, "Back", !can_back, {
                cx.listener(|this, _, _, cx| {
                    this.active_engine_call(|engine, id| { engine.go_back(id); });
                    cx.notify();
                })
            }))
            .child(Self::button("forward", IconName::ArrowRight, "Forward", false, {
                cx.listener(|this, _, _, cx| {
                    this.active_engine_call(|engine, id| { engine.go_forward(id); });
                    cx.notify();
                })
            }))
            .child(Self::button("reload-stop", if loading { IconName::X } else { IconName::RotateCw }, if loading { "Stop" } else { "Reload" }, false, {
                cx.listener(move |this, _, _, cx| {
                    if loading {
                        this.active_engine_call(|engine, id| { engine.stop(id); });
                    } else {
                        this.active_engine_call(|engine, id| { engine.reload(id); });
                    }
                    cx.notify();
                })
            }))
            .child(div().flex_1().child(Input::new(&self.address).clearable()))
            .child(Self::button("bookmark", IconName::Star, "Bookmark", false, {
                cx.listener(|this, _, _, cx| {
                    if let Some(active) = this.state.active_tab {
                        this.state.toggle_bookmark(active);
                    }
                    cx.notify();
                })
            }))
            .child(Self::button("palette", IconName::Command, "Command palette", false, {
                cx.listener(|this, _, window, cx| {
                    this.show_palette = !this.show_palette;
                    let focus = this.palette_input.read(cx).focus().clone();
                    window.focus(&focus, cx);
                    cx.notify();
                })
            }))
            .child(Self::button("history", IconName::History, "History", false, {
                cx.listener(|this, _, _, cx| {
                    this.show_history = !this.show_history;
                    this.show_downloads = false;
                    this.show_bookmarks = false;
                    cx.notify();
                })
            }))
            .child(Self::button("downloads", IconName::Download, "Downloads", false, {
                cx.listener(|this, _, _, cx| {
                    this.show_downloads = !this.show_downloads;
                    this.show_history = false;
                    this.show_bookmarks = false;
                    cx.notify();
                })
            }))
            .child(Self::button("theme", IconName::Moon, "Toggle light/dark", false, {
                cx.listener(|this, _, _, cx| this.toggle_theme(cx))
            }))
            .child(Self::button("settings", IconName::Settings, "Settings", false, {
                cx.listener(|this, _, _, cx| {
                    this.show_settings = !this.show_settings;
                    cx.notify();
                })
            }))
    }

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let column = div()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex()
            .flex_col()
            .bg(theme.colors.surface)
            .border_color(theme.colors.border)
            .when(!self.state.settings.sidebar_right, |el| el.border_r_1())
            .when(self.state.settings.sidebar_right, |el| el.border_l_1())
            .child(
                div().flex().items_center().justify_between().px_3().h(px(52.0))
                    .child(div().text_sm().font_weight(gpui::FontWeight::SEMIBOLD).child("Zen"))
                    .child(Self::button("new-tab", IconName::Plus, "New tab", false, {
                        cx.listener(|this, _, _, cx| this.new_tab("about:blank", false, cx))
                    }))
            )
            .child(
                div().id("workspace-strip").px_2().pb_2().flex().gap_1().children(
                    self.state.workspaces.iter().map(|workspace| {
                        let active = workspace.id == self.state.active_workspace;
                        div()
                            .id(("workspace", uuid_key(&workspace.id.0)))
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .text_xs()
                            .bg(if active { theme.colors.hover } else { gpui::transparent_black() })
                            .border_1()
                            .border_color(if active { theme.colors.accent } else { theme.colors.border })
                            .child(format!("{} {}", workspace.icon, workspace.name))
                            .on_mouse_down(MouseButton::Left, cx.listener({
                                let id = workspace.id;
                                move |this, _, _, cx| {
                                    this.state.select_workspace(id);
                                    if let Some(active) = this.state.active_tab {
                                        this.select_tab(active, cx);
                                    }
                                    cx.notify();
                                }
                            }))
                    }).collect::<Vec<_>>()
                )
            )
            .child(
                div().flex_1().id("tab-list").overflow_scroll().px_2().pb_2().flex().flex_col().gap_1().children(
                    self.state.ordered_workspace_tabs(self.state.active_workspace).into_iter().map(|tab| {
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
                            .bg(if active { theme.colors.hover } else { gpui::transparent_black() })
                            .hover(|el| el.bg(theme.colors.hover.opacity(0.65)))
                            .border_1()
                            .border_color(if active { theme.colors.border_strong } else { gpui::transparent_black() })
                            .on_mouse_down(MouseButton::Left, cx.listener(move |this, event: &MouseDownEvent, _, cx| {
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
                            }))
                            .child(
                                div().size(px(16.)).flex_none().flex().items_center().justify_center().text_xs().child(
                                    if essential { "◆" } else if pinned { "●" } else if matches!(load, Some(LoadState::Loading)) { "…" } else { "○" }
                                )
                            )
                            .child(
                                div().flex_1().min_w_0().flex().flex_col()
                                    .child(div().text_sm().whitespace_nowrap().overflow_hidden().text_ellipsis().child(title))
                                    .when(!pinned, |el| el.child(div().text_xs().text_color(theme.colors.fg_muted).whitespace_nowrap().overflow_hidden().text_ellipsis().child(url)))
                            )
                            .child(
                                div().invisible().group_hover("tab-row", |el| el.visible()).child(
                                    Self::button(("close-tab", uuid_key(&id.0)), IconName::X, "Close tab", false, {
                                        cx.listener(move |this, _, _, cx| {
                                            this.close_tab(id);
                                            cx.notify();
                                        })
                                    })
                                )
                            )
                    }).collect::<Vec<_>>()
                )
            )
            .child(
                div().p_2().border_t_1().border_color(theme.colors.border).flex().gap_1()
                    .child(Self::button("pin", IconName::Pin, "Pin active tab", false, {
                        cx.listener(|this, _, _, cx| {
                            if let Some(active) = this.state.active_tab { this.state.toggle_pinned(active); }
                            cx.notify();
                        })
                    }))
                    .child(Self::button("split-h", IconName::Columns2, "Split horizontally", false, {
                        cx.listener(|this, _, _, cx| this.split_active_with_recent(SplitLayout::Horizontal, cx))
                    }))
                    .child(Self::button("split-grid", IconName::LayoutGrid, "Grid split", false, {
                        cx.listener(|this, _, _, cx| this.split_active_with_recent(SplitLayout::Grid, cx))
                    }))
                    .child(Self::button("compact", IconName::PanelLeft, "Compact mode", false, {
                        cx.listener(|this, _, _, cx| this.toggle_compact(cx))
                    }))
                    .child(Self::button("bookmarks", IconName::BookOpen, "Bookmarks", false, {
                        cx.listener(|this, _, _, cx| {
                            this.show_bookmarks = !this.show_bookmarks;
                            this.show_history = false;
                            this.show_downloads = false;
                            cx.notify();
                        })
                    }))
            );
        column
    }

    fn render_web_content(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let viewport = window.viewport_size();
        let (_, _, width, height) = self.content_rect(viewport);
        self.resize_engine_content(width, height, window.scale_factor());
        let active = self.state.active_tab;
        let image = active.and_then(|id| self.frame_cache.get(&id).cloned());
        let title = self.state.active_tab().map(|tab| tab.display_title().to_string()).unwrap_or_else(|| "No tab".into());
        let load = self.state.active_tab().and_then(|tab| tab.load.clone());
        let engine_error = self.engine_error.clone();
        div()
            .id("web-content")
            .flex_1()
            .size_full()
            .bg(theme.colors.bg)
            .track_focus(&self.web_focus)
            .on_mouse_down(MouseButton::Left, cx.listener(|this, event: &MouseDownEvent, window, cx| {
                window.focus(&this.web_focus.clone(), cx);
                let point = this.web_point(event.position);
                this.active_engine_call(|engine, id| {
                    engine.input(id, servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                        servo::MouseButtonAction::Down,
                        servo::MouseButton::Primary,
                        point,
                    )));
                });
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, event: &MouseUpEvent, _, _| {
                let point = this.web_point(event.position);
                this.active_engine_call(|engine, id| {
                    engine.input(id, servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                        servo::MouseButtonAction::Up,
                        servo::MouseButton::Primary,
                        point,
                    )));
                });
            }))
            .on_mouse_down(MouseButton::Right, cx.listener(|this, event: &MouseDownEvent, _, _| {
                let point = this.web_point(event.position);
                this.active_engine_call(|engine, id| {
                    engine.input(id, servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                        servo::MouseButtonAction::Down,
                        servo::MouseButton::Secondary,
                        point,
                    )));
                });
            }))
            .on_mouse_up(MouseButton::Right, cx.listener(|this, event: &MouseUpEvent, _, _| {
                let point = this.web_point(event.position);
                this.active_engine_call(|engine, id| {
                    engine.input(id, servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                        servo::MouseButtonAction::Up,
                        servo::MouseButton::Secondary,
                        point,
                    )));
                });
            }))
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, _| {
                let point = this.web_point(event.position);
                this.active_engine_call(|engine, id| {
                    engine.input(id, servo::InputEvent::MouseMove(servo::MouseMoveEvent::new(point)));
                });
            }))
            .on_scroll(cx.listener(|this, event: &ScrollEvent, _, _| {
                let point = this.web_point(event.position);
                let (x, y) = match event.delta {
                    ScrollDelta::Pixels(delta) => (f32::from(delta.x) as f64, f32::from(delta.y) as f64),
                    ScrollDelta::Lines(delta) => (delta.x as f64 * 48.0, delta.y as f64 * 48.0),
                };
                let mut modifiers = servo::Modifiers::empty();
                if event.modifiers.shift { modifiers |= servo::Modifiers::SHIFT; }
                if event.modifiers.control { modifiers |= servo::Modifiers::CONTROL; }
                if event.modifiers.alt { modifiers |= servo::Modifiers::ALT; }
                this.active_engine_call(|engine, id| {
                    engine.input(id, servo::InputEvent::Wheel(servo::WheelEvent::new(
                        servo::WheelDelta { x, y, z: 0.0, mode: servo::WheelMode::DeltaPixel },
                        point,
                        modifiers,
                    )));
                });
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                this.forward_key(&event.keystroke, true);
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                this.forward_key(&event.keystroke, false);
            }))
            .child(
                if let Some(image) = image {
                    div().size_full().child(img(ImageSource::Render(image.clone())).id("web-frame").size_full().object_fit(gpui::ObjectFit::Fill)).into_any_element()
                } else {
                    div().size_full().flex().items_center().justify_center().flex_col().gap_3().child(
                        div().text_lg().font_weight(gpui::FontWeight::SEMIBOLD).child(
                            engine_error.unwrap_or_else(|| match load {
                                Some(LoadState::Loading) => format!("Loading {title}"),
                                Some(LoadState::Failed(error)) => format!("Failed: {error}"),
                                Some(LoadState::Crashed(error)) => format!("Crashed: {error}"),
                                _ => format!("Open a page — {title}"),
                            })
                        )
                    ).child(
                        div().text_sm().text_color(theme.colors.fg_muted).child("Servo renders web content offscreen into this native GPUI view; first frame appears after navigation.")
                    ).into_any_element()
                }
            )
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
            .child(div().w(px(360.)).child(Input::new(&self.find_input).clearable()))
            .child(div().text_sm().text_color(theme.colors.fg_muted).child(
                self.find_matches.map_or("Type to search page text".into(), |count| format!("{count} matches (Servo highlight API unavailable)"))
            ))
            .child(Self::button("close-find", IconName::X, "Close find", false, {
                cx.listener(|this, _, _, cx| {
                    this.find_visible = false;
                    cx.notify();
                })
            }))
    }

    fn render_panel(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let mut rows: Vec<(String, String)> = Vec::new();
        let title = if self.show_history {
            rows.extend(self.state.history.iter().rev().take(100).map(|entry| (entry.title.clone(), entry.url.clone())));
            "History"
        } else if self.show_downloads {
            rows.extend(self.state.downloads.iter().rev().map(|download| (format!("{:?} — {} bytes", download.state, download.received), download.url.clone())));
            "Downloads"
        } else {
            rows.extend(self.state.bookmarks.iter().rev().map(|bookmark| (bookmark.title.clone(), bookmark.url.clone())));
            "Bookmarks"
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
            .child(div().flex().items_center().justify_between().child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title)).child(
                Self::button("close-panel", IconName::X, "Close panel", false, cx.listener(|this, _, _, cx| {
                    this.show_history = false;
                    this.show_downloads = false;
                    this.show_bookmarks = false;
                    cx.notify();
                }))
            ))
            .children(rows.into_iter().enumerate().map(|(index, (title, url))| {
                div()
                    .id(("panel-row", index))
                    .p_2()
                    .rounded_md()
                    .hover(|el| el.bg(theme.colors.hover))
                    .on_mouse_down(MouseButton::Left, cx.listener({
                        let url = url.clone();
                        move |this, _, _, cx| {
                        this.navigate_active(&url, cx);
                        this.show_history = false;
                        this.show_downloads = false;
                        this.show_bookmarks = false;
                    }
                    }))
                    .child(div().text_sm().child(if title.is_empty() { url.clone() } else { title }))
                    .child(div().text_xs().text_color(theme.colors.fg_muted).child(url))
            }).collect::<Vec<_>>())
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
            .children(results.into_iter().take(12).map(|tab| {
                let id = tab.id;
                div()
                    .id(("palette-tab", uuid_key(&id.0)))
                    .p_2()
                    .rounded_md()
                    .hover(|el| el.bg(theme.colors.hover))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        this.select_tab(id, cx);
                        this.show_palette = false;
                    }))
                    .child(div().text_sm().child(tab.display_title().to_string()))
                    .child(div().text_xs().text_color(theme.colors.fg_muted).child(tab.url.clone()))
            }).collect::<Vec<_>>())
            .child(div().text_xs().text_color(theme.colors.fg_muted).child("Enter selects the first result, or navigates/searches when no tab matches."))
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
            .child(div().text_sm().child("Permissions camera/microphone/geolocation/notifications are Ask in state, but Servo 0.9 currently receives deny-by-default until an approval UI is implemented."))
            .child(div().text_sm().text_color(theme.colors.warning).child("Experimental engine security: multiprocess/sandbox are requested; browser security is not production-certified."))
            .child(div().flex().gap_2().children([
                ely_core::buttons::Button::new("clear-data", "Clear data").on_click(cx.listener(|this, _, _, cx| {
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
            .when(sidebar_visible && !sidebar_right, |el| el.child(self.render_sidebar(cx)))
            .child(self.render_web_content(window, cx))
            .when(sidebar_visible && sidebar_right, |el| el.child(self.render_sidebar(cx)));
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(colors.bg)
            .text_color(colors.fg)
            .font_family(font_family)
            .key_context("ZenBrowser")
            .track_focus(&self.web_focus)
            .on_action(cx.listener(|this, _: &NewTab, _, cx| this.new_tab("about:blank", false, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                if let Some(active) = this.state.active_tab { this.close_tab(active); }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ReopenTab, _, cx| this.reopen_tab(cx)))
            .on_action(cx.listener(|this, _: &FocusAddress, window, cx| this.focus_address(window, cx)))
            .on_action(cx.listener(|this, _: &Reload, _, cx| {
                this.active_engine_call(|engine, id| { engine.reload(id); });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &Stop, _, cx| {
                this.active_engine_call(|engine, id| { engine.stop(id); });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &GoBack, _, cx| {
                this.active_engine_call(|engine, id| { engine.go_back(id); });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &GoForward, _, cx| {
                this.active_engine_call(|engine, id| { engine.go_forward(id); });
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
                if let Some(active) = this.state.active_tab { this.state.toggle_bookmark(active); }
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
            .on_action(cx.listener(|this, _: &SplitHorizontal, _, cx| this.split_active_with_recent(SplitLayout::Horizontal, cx)))
            .on_action(cx.listener(|this, _: &SplitVertical, _, cx| this.split_active_with_recent(SplitLayout::Vertical, cx)))
            .on_action(cx.listener(|this, _: &SplitGrid, _, cx| this.split_active_with_recent(SplitLayout::Grid, cx)))
            .on_action(cx.listener(|this, _: &Unsplit, _, cx| this.unsplit_active(cx)))
            .when(toolbar_visible, |el| el.child(self.render_toolbar(cx)))
            .when(self.find_visible, |el| el.child(self.render_find_bar(cx)))
            .child(content)
            .child(
                div().h(px(22.)).w_full().px_2().flex().items_center().text_xs().text_color(colors.fg_muted).bg(colors.surface).child(self.status.clone())
            )
            .when(self.show_history || self.show_downloads || self.show_bookmarks, |el| el.child(self.render_panel(cx)))
            .when(self.show_palette, |el| el.child(self.render_palette(cx)))
            .when(self.show_settings, |el| el.child(self.render_settings(cx)))
    }
}

fn uuid_key(uuid: &uuid::Uuid) -> u64 {
    u64::from_le_bytes(uuid.as_bytes()[..8].try_into().unwrap_or_default())
}

fn render_image(mut rgba: image::RgbaImage) -> Arc<RenderImage> {
    for pixel in rgba.chunks_exact_mut(4) {
        pixel.swap(0, 2);
    }
    let buffer = image::ImageBuffer::<image::Rgba<u8>, Vec<u8>>::from_raw(rgba.width(), rgba.height(), rgba.into_raw())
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
    ]);
}

pub fn wake_channel() -> (futures::channel::mpsc::UnboundedSender<()>, UnboundedReceiver<()>) {
    unbounded()
}
