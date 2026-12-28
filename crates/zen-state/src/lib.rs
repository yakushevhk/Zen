//! Browser state independent from a web engine.

mod groups;

pub use groups::TabGroup;
use std::collections::{HashMap, HashSet};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

pub const MAX_CLOSED_TABS: usize = 50;
pub const MAX_HISTORY_ENTRIES: usize = 20_000;
pub const MAX_WORKSPACE_MEMORY: usize = 64;
pub const MAX_SCROLL_OFFSETS: usize = 256;
pub const DEFAULT_SEARCH_ENGINE: &str = "https://duckduckgo.com/?q=%s";

pub fn is_valid_search_engine_template(template: &str) -> bool {
    if template.len() > 2048 || !template.contains("%s") {
        return false;
    }
    let Ok(url) = url::Url::parse(&template.replace("%s", "test")) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TabId(pub Uuid);

impl TabId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for TabId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct WorkspaceId(pub Uuid);

impl WorkspaceId {
    pub fn new() -> Self {
        Self(Uuid::new_v4())
    }
}

impl Default for WorkspaceId {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub enum LoadState {
    Loading,
    Complete,
    /// The load was interrupted (stop, navigation race or shutdown) before
    /// completion. Distinct from Complete so a hibernation restore is not
    /// mistaken for a successful reload and scroll/retry state survives.
    Stopped,
    Failed(String),
    Crashed(String),
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum TabLifecycle {
    #[default]
    Loaded,
    Background,
    Suspended,
    Restoring,
    Crashed,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    pub workspace: WorkspaceId,
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub custom_label: Option<String>,
    pub favicon: Option<Vec<u8>>,
    pub pinned: bool,
    pub essential: bool,
    #[serde(default)]
    pub muted: bool,
    pub group: Option<String>,
    pub private: bool,
    pub load: Option<LoadState>,
    #[serde(default)]
    pub lifecycle: TabLifecycle,
    pub zoom: f32,
}

impl Tab {
    pub fn new(workspace: WorkspaceId, url: impl Into<String>, private: bool) -> Self {
        let url = url.into();
        Self {
            id: TabId::new(),
            workspace,
            title: if url == "about:blank" {
                "New Tab".into()
            } else {
                url.clone()
            },
            url,
            custom_label: None,
            favicon: None,
            pinned: false,
            essential: false,
            muted: false,
            group: None,
            private,
            load: None,
            lifecycle: TabLifecycle::Loaded,
            zoom: 1.0,
        }
    }

    pub fn display_title(&self) -> &str {
        if let Some(label) = self
            .custom_label
            .as_deref()
            .filter(|label| !label.trim().is_empty())
        {
            label
        } else if self.title.trim().is_empty() {
            &self.url
        } else {
            &self.title
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Workspace {
    pub id: WorkspaceId,
    pub name: String,
    pub color: String,
    pub icon: String,
    pub container: Option<String>,
}

impl Workspace {
    pub fn new(name: impl Into<String>, color: impl Into<String>, icon: impl Into<String>) -> Self {
        Self {
            id: WorkspaceId::new(),
            name: name.into(),
            color: color.into(),
            icon: icon.into(),
            container: None,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ClosedTab {
    pub tab: Tab,
    pub position: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Bookmark {
    /// Stable within this profile once assigned. Empty values in pre-library
    /// session files are migrated in `BrowserState::normalize`.
    #[serde(default)]
    pub id: String,
    pub url: String,
    pub title: String,
    pub folder: String,
    #[serde(default)]
    pub created_unix: i64,
    #[serde(default)]
    pub updated_unix: i64,
}

impl Bookmark {
    pub fn new(
        url: impl Into<String>,
        title: impl Into<String>,
        folder: impl Into<String>,
    ) -> Self {
        Self {
            id: Uuid::new_v4().to_string(),
            url: url.into(),
            title: title.into(),
            folder: folder.into(),
            created_unix: 0,
            updated_unix: 0,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub timestamp_unix: i64,
    pub private: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DownloadState {
    InProgress,
    Complete,
    Cancelled,
    Failed(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Download {
    pub id: String,
    pub url: String,
    pub path: String,
    pub state: DownloadState,
    pub received: u64,
    pub total: Option<u64>,
    #[serde(default)]
    pub file_name: String,
    #[serde(default)]
    pub content_type: String,
    #[serde(default)]
    pub created_unix: i64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum CompactMode {
    Off,
    HideSidebar,
    HideToolbar,
    HideBoth,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PermissionDecision {
    Ask,
    Allow,
    Deny,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum HomePage {
    /// Native blank/new-tab surface. This is the default and never performs a network request.
    #[default]
    Blank,
    /// The repository's controlled loopback fixture, intended only for local preview/testing.
    LoopbackFixture,
}

impl HomePage {
    pub const LOOPBACK_FIXTURE_URL: &'static str = "http://127.0.0.1:8123/browser-test.html";

    pub fn url(self) -> &'static str {
        match self {
            Self::Blank => "about:blank",
            Self::LoopbackFixture => Self::LOOPBACK_FIXTURE_URL,
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BrowserSettings {
    pub theme: ThemeMode,
    pub compact: CompactMode,
    pub sidebar_right: bool,
    pub glance_trigger: GlanceTrigger,
    pub camera: PermissionDecision,
    pub microphone: PermissionDecision,
    pub geolocation: PermissionDecision,
    pub notifications: PermissionDecision,
    pub search_engine: String,
    pub restore_session: bool,
    pub ctrl_tab_recent: bool,
    #[serde(default)]
    pub permission_overrides: HashMap<String, PermissionDecision>,
    #[serde(default = "default_sidebar_width")]
    pub sidebar_width: f32,
    /// Automatic inactive-tab hibernation. Default off: suspension discards
    /// arbitrary page state, so it must be an explicit user opt-in. Old settings
    /// files lack this field and therefore migrate to `false`.
    #[serde(default)]
    pub hibernate_inactive_tabs: bool,
    /// Home target limited to safe local choices; there is no implicit remote home.
    #[serde(default)]
    pub home_page: HomePage,
    /// Upstream-style single-toolbar mode is the default; this opt-in restores the
    /// separate horizontal navigation toolbar.
    #[serde(default)]
    pub expanded_toolbar: bool,
}

fn default_sidebar_width() -> f32 {
    186.0
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            compact: CompactMode::Off,
            sidebar_right: false,
            glance_trigger: GlanceTrigger::ShiftClick,
            camera: PermissionDecision::Ask,
            microphone: PermissionDecision::Ask,
            geolocation: PermissionDecision::Ask,
            notifications: PermissionDecision::Ask,
            search_engine: DEFAULT_SEARCH_ENGINE.into(),
            restore_session: true,
            ctrl_tab_recent: false,
            permission_overrides: HashMap::new(),
            sidebar_width: default_sidebar_width(),
            hibernate_inactive_tabs: false,
            home_page: HomePage::Blank,
            expanded_toolbar: false,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum GlanceTrigger {
    AltClick,
    CtrlClick,
    ShiftClick,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct SplitGroup {
    pub id: String,
    pub tabs: Vec<TabId>,
    pub layout: SplitLayout,
    pub ratios: Vec<f32>,
}

impl SplitGroup {
    pub fn new(tabs: Vec<TabId>, layout: SplitLayout) -> Option<Self> {
        if tabs.len() < 2 || tabs.len() > 4 {
            return None;
        }
        let ratios = vec![1.0 / tabs.len() as f32; tabs.len()];
        Some(Self {
            id: Uuid::new_v4().to_string(),
            tabs,
            layout,
            ratios,
        })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitLayout {
    Horizontal,
    Vertical,
    Grid,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BrowserState {
    pub workspaces: Vec<Workspace>,
    pub tabs: Vec<Tab>,
    pub active_workspace: WorkspaceId,
    pub active_tab: Option<TabId>,
    pub closed: Vec<ClosedTab>,
    pub bookmarks: Vec<Bookmark>,
    pub history: Vec<HistoryEntry>,
    pub downloads: Vec<Download>,
    pub split_groups: Vec<SplitGroup>,
    #[serde(default)]
    pub tab_groups: Vec<TabGroup>,
    pub settings: BrowserSettings,
    /// Last active tab per workspace, persisted so a restart restores the same
    /// per-space selection instead of falling back to the first tab. Entries are
    /// validated on load: stale, deleted or cross-workspace targets are dropped.
    #[serde(default)]
    pub workspace_last_active: HashMap<WorkspaceId, TabId>,
    /// Scroll positions of hibernated tabs: (x, y, url at suspension time). The URL
    /// is part of the key material so a restore only applies when the tab still
    /// shows the same document; offsets never capture form or DOM content.
    #[serde(default)]
    pub scroll_offsets: HashMap<TabId, (f64, f64, String)>,
    #[serde(skip)]
    history_index: HashMap<String, usize>,
}

impl Default for BrowserState {
    fn default() -> Self {
        let workspace = Workspace::new("Space", "#8b8b93", "folder");
        let active_workspace = workspace.id;
        Self {
            workspaces: vec![workspace],
            tabs: Vec::new(),
            active_workspace,
            active_tab: None,
            closed: Vec::new(),
            bookmarks: Vec::new(),
            history: Vec::new(),
            downloads: Vec::new(),
            split_groups: Vec::new(),
            tab_groups: Vec::new(),
            settings: BrowserSettings::default(),
            workspace_last_active: HashMap::new(),
            scroll_offsets: HashMap::new(),
            history_index: HashMap::new(),
        }
    }
}

impl BrowserState {
    pub fn new_tab(&mut self, url: impl Into<String>, private: bool) -> TabId {
        let tab = Tab::new(self.active_workspace, url, private);
        let id = tab.id;
        self.tabs.push(tab);
        self.active_tab = Some(id);
        id
    }

    pub fn tab(&self, id: TabId) -> Option<&Tab> {
        self.tabs.iter().find(|tab| tab.id == id)
    }

    pub fn tab_mut(&mut self, id: TabId) -> Option<&mut Tab> {
        self.tabs.iter_mut().find(|tab| tab.id == id)
    }

    pub fn active_tab(&self) -> Option<&Tab> {
        self.active_tab.and_then(|id| self.tab(id))
    }

    pub fn workspace_tabs(&self, workspace: WorkspaceId) -> impl Iterator<Item = &Tab> {
        self.tabs
            .iter()
            .filter(move |tab| tab.workspace == workspace)
    }

    pub fn ordered_workspace_tabs(&self, workspace: WorkspaceId) -> Vec<&Tab> {
        let mut tabs: Vec<_> = self.workspace_tabs(workspace).collect();
        tabs.sort_by_key(|tab| (!tab.essential, !tab.pinned));
        tabs
    }

    pub fn close_tab(&mut self, id: TabId) -> Option<Tab> {
        let position = self.tabs.iter().position(|tab| tab.id == id)?;
        let tab = self.tabs.remove(position);
        self.closed.push(ClosedTab {
            tab: tab.clone(),
            position,
        });
        if self.closed.len() > MAX_CLOSED_TABS {
            let excess = self.closed.len() - MAX_CLOSED_TABS;
            self.closed.drain(..excess);
        }
        for group in &mut self.split_groups {
            if let Some(index) = group.tabs.iter().position(|tab_id| *tab_id == id) {
                group.tabs.remove(index);
                if index < group.ratios.len() {
                    group.ratios.remove(index);
                }
            }
            normalize_split_ratios(group);
        }
        self.split_groups.retain(|group| group.tabs.len() > 1);
        if self.active_tab == Some(id) {
            self.active_tab = self
                .tabs
                .iter()
                .rev()
                .find(|tab| tab.workspace == self.active_workspace)
                .map(|tab| tab.id)
                .or_else(|| self.tabs.last().map(|tab| tab.id));
        }
        self.sync_active_workspace();
        Some(tab)
    }

    pub fn reopen_closed_tab(&mut self) -> Option<TabId> {
        let closed = self.closed.pop()?;
        let position = closed.position.min(self.tabs.len());
        let id = closed.tab.id;
        self.tabs.insert(position, closed.tab);
        self.active_workspace = self.tabs[position].workspace;
        self.active_tab = Some(id);
        Some(id)
    }

    pub fn select_tab(&mut self, id: TabId) -> bool {
        if let Some(tab) = self.tab(id) {
            self.active_workspace = tab.workspace;
            self.active_tab = Some(id);
            true
        } else {
            false
        }
    }

    pub fn select_workspace(&mut self, id: WorkspaceId) {
        if !self.workspaces.iter().any(|workspace| workspace.id == id) {
            return;
        }
        self.active_workspace = id;
        if self.active_tab().is_none_or(|tab| tab.workspace != id) {
            self.active_tab = self.workspace_tabs(id).last().map(|tab| tab.id);
        }
    }

    fn sync_active_workspace(&mut self) {
        if let Some(workspace) = self
            .active_tab
            .and_then(|id| self.tab(id).map(|tab| tab.workspace))
        {
            self.active_workspace = workspace;
        }
    }

    pub fn add_workspace(
        &mut self,
        name: impl Into<String>,
        color: impl Into<String>,
        icon: impl Into<String>,
    ) -> WorkspaceId {
        let workspace = Workspace::new(name, color, icon);
        let id = workspace.id;
        self.workspaces.push(workspace);
        self.active_workspace = id;
        self.active_tab = None;
        id
    }

    pub fn rename_workspace(&mut self, id: WorkspaceId, name: impl Into<String>) -> bool {
        let name = name.into();
        if name.trim().is_empty() {
            return false;
        }
        if let Some(workspace) = self
            .workspaces
            .iter_mut()
            .find(|workspace| workspace.id == id)
        {
            workspace.name = name.trim().to_string();
            true
        } else {
            false
        }
    }

    pub fn update_workspace(
        &mut self,
        id: WorkspaceId,
        name: impl Into<String>,
        color: impl Into<String>,
        icon: impl Into<String>,
    ) -> bool {
        let name = name.into();
        let color = color.into();
        let icon = icon.into();
        if name.trim().is_empty() || !valid_workspace_color(&color) || !valid_workspace_icon(&icon)
        {
            return false;
        }
        let Some(workspace) = self
            .workspaces
            .iter_mut()
            .find(|workspace| workspace.id == id)
        else {
            return false;
        };
        workspace.name = name.trim().to_string();
        workspace.color = color.to_lowercase();
        workspace.icon = icon;
        true
    }

    pub fn create_workspace_validated(
        &mut self,
        name: impl Into<String>,
        color: impl Into<String>,
        icon: impl Into<String>,
    ) -> Option<WorkspaceId> {
        let name = name.into();
        let color = color.into();
        let icon = icon.into();
        if name.trim().is_empty() || !valid_workspace_color(&color) || !valid_workspace_icon(&icon)
        {
            return None;
        }
        Some(self.add_workspace(name.trim(), color.to_lowercase(), icon))
    }

    pub fn delete_workspace_close_tabs(&mut self, id: WorkspaceId) -> bool {
        if self.workspaces.len() <= 1 || !self.workspaces.iter().any(|workspace| workspace.id == id)
        {
            return false;
        }
        let deleting_active_workspace = self.active_workspace == id;
        let tabs: Vec<_> = self
            .tabs
            .iter()
            .filter(|tab| tab.workspace == id)
            .map(|tab| tab.id)
            .collect();
        for tab in tabs {
            self.close_tab(tab);
        }
        self.workspaces.retain(|workspace| workspace.id != id);
        self.workspace_last_active
            .retain(|workspace, _| *workspace != id);
        if deleting_active_workspace {
            if let Some(first) = self.workspaces.first() {
                self.active_workspace = first.id;
            }
            self.active_tab = self
                .workspace_last_active
                .get(&self.active_workspace)
                .copied()
                .filter(|id| {
                    self.tab(*id)
                        .is_some_and(|tab| tab.workspace == self.active_workspace)
                })
                .or_else(|| {
                    self.workspace_tabs(self.active_workspace)
                        .last()
                        .map(|tab| tab.id)
                });
        }
        true
    }

    pub fn move_tab_before(&mut self, id: TabId, target: TabId) -> bool {
        if id == target {
            return false;
        }
        let Some(old_index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        let tab = self.tabs.remove(old_index);
        let Some(target_index) = self.tabs.iter().position(|tab| tab.id == target) else {
            self.tabs.insert(old_index, tab);
            return false;
        };
        self.tabs.insert(target_index, tab);
        true
    }

    pub fn move_tab(&mut self, id: TabId, new_index: usize) -> bool {
        let Some(old_index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        let tab = self.tabs.remove(old_index);
        self.tabs.insert(new_index.min(self.tabs.len()), tab);
        true
    }

    pub fn move_tab_to_workspace(&mut self, id: TabId, workspace: WorkspaceId) -> bool {
        if !self.workspaces.iter().any(|item| item.id == workspace) {
            return false;
        }
        if let Some(tab) = self.tab_mut(id) {
            tab.workspace = workspace;
            // Groups are workspace-scoped: moving across workspaces drops membership.
            tab.group = None;
            true
        } else {
            false
        }
    }

    pub fn toggle_pinned(&mut self, id: TabId) -> bool {
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        tab.pinned = !tab.pinned;
        if tab.pinned {
            // Pinned tabs live in the separate pinned section and cannot stay grouped.
            tab.group = None;
        }
        true
    }

    pub fn toggle_essential(&mut self, id: TabId) -> bool {
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        tab.essential = !tab.essential;
        if tab.essential {
            tab.pinned = true;
            tab.group = None;
        }
        true
    }

    pub fn permission_decision(&self, host: &str, feature: &str) -> PermissionDecision {
        if let Some(decision) = self
            .settings
            .permission_overrides
            .get(&format!("{feature}:{host}"))
            .copied()
        {
            return decision;
        }
        match feature {
            "camera" => self.settings.camera,
            "microphone" => self.settings.microphone,
            "geolocation" => self.settings.geolocation,
            "notifications" => self.settings.notifications,
            _ => PermissionDecision::Ask,
        }
    }

    pub fn set_permission_decision(
        &mut self,
        host: &str,
        feature: &str,
        decision: PermissionDecision,
    ) {
        self.settings
            .permission_overrides
            .insert(format!("{feature}:{host}"), decision);
    }

    pub fn clear_history_since(&mut self, cutoff_unix: Option<i64>) -> usize {
        let before = self.history.len();
        match cutoff_unix {
            None => self.history.clear(),
            Some(cutoff) => self.history.retain(|entry| entry.timestamp_unix < cutoff),
        }
        let removed = before - self.history.len();
        if removed > 0 {
            self.rebuild_history_index();
        }
        removed
    }

    pub fn split_tabs(&mut self, tabs: Vec<TabId>, layout: SplitLayout) -> Option<String> {
        if tabs.len() < 2 || tabs.len() > 4 {
            return None;
        }
        let mut seen = HashSet::new();
        if !tabs.iter().all(|id| seen.insert(*id)) {
            return None;
        }
        let first_workspace = self.tab(*tabs.first()?)?.workspace;
        if !tabs.iter().all(|id| {
            self.tab(*id)
                .is_some_and(|tab| tab.workspace == first_workspace)
        }) {
            return None;
        }
        let group = SplitGroup::new(tabs, layout)?;
        let id = group.id.clone();
        self.split_groups
            .retain(|existing| !existing.tabs.iter().any(|tab| group.tabs.contains(tab)));
        self.split_groups.push(group);
        Some(id)
    }

    /// Creates a blank tab beside `active`, inheriting the active tab's workspace
    /// and privacy context. When `active` is already split the blank pane is inserted
    /// next to it and shares half of its ratio, up to the four-pane split limit.
    pub fn new_empty_split_tab(
        &mut self,
        active: TabId,
        layout: SplitLayout,
    ) -> Option<(TabId, String)> {
        let active_tab = self.tab(active)?;
        if active_tab.workspace != self.active_workspace {
            return None;
        }
        let private = active_tab.private;
        let existing = self.split_for_tab(active).cloned();
        if existing.as_ref().is_some_and(|group| group.tabs.len() >= 4) {
            return None;
        }
        let blank = self.new_tab("about:blank", private);
        if let Some(existing) = existing {
            let group = self
                .split_groups
                .iter_mut()
                .find(|group| group.id == existing.id)?;
            let index = group.tabs.iter().position(|tab| *tab == active)?;
            if group.ratios.len() != group.tabs.len() {
                normalize_split_ratios(group);
            }
            let insert = index + 1;
            group.tabs.insert(insert, blank);
            group.ratios = vec![1.0 / group.tabs.len() as f32; group.tabs.len()];
            return Some((blank, existing.id));
        }
        let group = self.split_tabs(vec![active, blank], layout)?;
        Some((blank, group))
    }

    /// Replaces one pane with an existing tab in-place, preserving layout, position
    /// and ratio. The replacement must be a different live tab in the same workspace
    /// and privacy context, and must not already belong to a split group. Invalid
    /// selections are rejected before any mutation.
    pub fn replace_split_tab(&mut self, pane: TabId, replacement: TabId) -> bool {
        if pane == replacement
            || self.split_for_tab(replacement).is_some()
            || !self
                .split_groups
                .iter()
                .any(|group| group.tabs.contains(&pane))
        {
            return false;
        }
        let (Some(pane_tab), Some(replacement_tab)) = (self.tab(pane), self.tab(replacement))
        else {
            return false;
        };
        if pane_tab.workspace != replacement_tab.workspace
            || pane_tab.private != replacement_tab.private
        {
            return false;
        }
        let Some(group) = self
            .split_groups
            .iter_mut()
            .find(|group| group.tabs.contains(&pane))
        else {
            return false;
        };
        let Some(index) = group.tabs.iter().position(|tab| *tab == pane) else {
            return false;
        };
        group.tabs[index] = replacement;
        true
    }

    pub fn set_split_layout(&mut self, tab: TabId, layout: SplitLayout) -> bool {
        let Some(group) = self
            .split_groups
            .iter_mut()
            .find(|group| group.tabs.contains(&tab))
        else {
            return false;
        };
        group.layout = layout;
        normalize_split_ratios(group);
        true
    }

    pub fn update_split_ratios(&mut self, group_id: &str, ratios: Vec<f32>) -> bool {
        let Some(group) = self
            .split_groups
            .iter_mut()
            .find(|group| group.id == group_id)
        else {
            return false;
        };
        if ratios.len() != group.tabs.len()
            || !ratios.iter().all(|ratio| ratio.is_finite() && *ratio > 0.0)
        {
            return false;
        }
        let sum: f32 = ratios.iter().sum();
        if !sum.is_finite() || sum <= 0.0 {
            return false;
        }
        group.ratios = ratios.into_iter().map(|ratio| ratio / sum).collect();
        true
    }

    pub fn unsplit(&mut self, group_id: &str) -> bool {
        let before = self.split_groups.len();
        self.split_groups.retain(|group| group.id != group_id);
        before != self.split_groups.len()
    }

    pub fn split_for_tab(&self, id: TabId) -> Option<&SplitGroup> {
        self.split_groups
            .iter()
            .find(|group| group.tabs.contains(&id))
    }

    pub fn add_history(
        &mut self,
        url: impl Into<String>,
        title: impl Into<String>,
        timestamp_unix: i64,
        private: bool,
    ) {
        if private {
            return;
        }
        let url = url.into();
        let mut title = title.into();
        let key = canonical_history_key(&url);
        if self.history_index.len() != self.history.len() {
            self.rebuild_history_index();
        }
        if let Some(index) = self.history_index.get(&key).copied() {
            let existing = self.history.remove(index);
            if title.trim().is_empty() {
                title = existing.title;
            }
            self.rebuild_history_index();
        }
        if title.trim().is_empty() {
            title = url.clone();
        }
        let index = self.history.len();
        self.history.push(HistoryEntry {
            url,
            title,
            timestamp_unix,
            private,
        });
        self.history_index.insert(key, index);
        if self.history.len() > MAX_HISTORY_ENTRIES {
            let excess = self.history.len() - MAX_HISTORY_ENTRIES;
            self.history.drain(..excess);
            self.rebuild_history_index();
        }
    }

    pub fn update_history_title(&mut self, url: &str, title: &str) -> bool {
        if title.trim().is_empty() {
            return false;
        }
        if self.history_index.len() != self.history.len() {
            self.rebuild_history_index();
        }
        let Some(index) = self.history_index.get(&canonical_history_key(url)).copied() else {
            return false;
        };
        let Some(entry) = self.history.get_mut(index) else {
            return false;
        };
        entry.title = title.trim().to_string();
        true
    }

    fn rebuild_history_index(&mut self) {
        self.history_index = self
            .history
            .iter()
            .enumerate()
            .map(|(index, entry)| (canonical_history_key(&entry.url), index))
            .collect();
    }

    pub fn toggle_bookmark(&mut self, tab: TabId) -> bool {
        let Some(tab) = self.tab(tab).cloned() else {
            return false;
        };
        if let Some(index) = self
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.url == tab.url)
        {
            self.bookmarks.remove(index);
            return false;
        }
        self.add_bookmark(tab.url, tab.title, "Bookmarks").is_some()
    }

    pub fn add_bookmark(
        &mut self,
        url: impl Into<String>,
        title: impl Into<String>,
        folder: impl Into<String>,
    ) -> Option<String> {
        let url = url.into();
        if !valid_library_url(&url) || self.bookmark_for_url(&url).is_some() {
            return None;
        }
        let mut bookmark = Bookmark::new(url, title.into(), folder.into());
        if bookmark.title.trim().is_empty() {
            bookmark.title = bookmark.url.clone();
        }
        if bookmark.folder.trim().is_empty() {
            bookmark.folder = "Bookmarks".into();
        }
        let id = bookmark.id.clone();
        self.bookmarks.push(bookmark);
        Some(id)
    }

    pub fn bookmark_for_url(&self, url: &str) -> Option<&Bookmark> {
        let key = canonical_history_key(url);
        self.bookmarks
            .iter()
            .find(|bookmark| canonical_history_key(&bookmark.url) == key)
    }

    pub fn bookmark_mut(&mut self, id: &str) -> Option<&mut Bookmark> {
        self.bookmarks.iter_mut().find(|bookmark| bookmark.id == id)
    }

    /// Edits a bookmark atomically. URL edits keep the stable id, reject duplicate
    /// canonical targets and leave the existing bookmark untouched on validation failure.
    pub fn update_bookmark(
        &mut self,
        id: &str,
        title: impl Into<String>,
        url: impl Into<String>,
        folder: impl Into<String>,
    ) -> bool {
        let title = title.into();
        let url = url.into();
        let folder = folder.into();
        if title.trim().is_empty() || folder.trim().is_empty() || !valid_library_url(&url) {
            return false;
        }
        let key = canonical_history_key(&url);
        if self
            .bookmarks
            .iter()
            .any(|bookmark| bookmark.id != id && canonical_history_key(&bookmark.url) == key)
        {
            return false;
        }
        let now = unix_now();
        let Some(bookmark) = self.bookmark_mut(id) else {
            return false;
        };
        bookmark.title = title.trim().to_string();
        bookmark.url = url;
        bookmark.folder = folder.trim().to_string();
        bookmark.updated_unix = now;
        true
    }

    pub fn delete_bookmark(&mut self, id: &str) -> Option<Bookmark> {
        let index = self
            .bookmarks
            .iter()
            .position(|bookmark| bookmark.id == id)?;
        Some(self.bookmarks.remove(index))
    }

    pub fn bookmark_folders(&self) -> Vec<String> {
        let mut folders: Vec<_> = self
            .bookmarks
            .iter()
            .map(|bookmark| bookmark.folder.clone())
            .collect();
        folders.sort();
        folders.dedup();
        folders
    }

    pub fn remove_history_url(&mut self, url: &str) -> bool {
        let key = canonical_history_key(url);
        let before = self.history.len();
        self.history
            .retain(|entry| canonical_history_key(&entry.url) != key);
        if self.history.len() != before {
            self.rebuild_history_index();
            true
        } else {
            false
        }
    }

    /// Deletes entries whose latest visit timestamp falls in `[start_unix, end_unix]`.
    pub fn remove_history_range(&mut self, start_unix: i64, end_unix: i64) -> usize {
        if end_unix < start_unix {
            return 0;
        }
        let before = self.history.len();
        self.history
            .retain(|entry| !(start_unix..=end_unix).contains(&entry.timestamp_unix));
        let removed = before - self.history.len();
        if removed > 0 {
            self.rebuild_history_index();
        }
        removed
    }

    pub fn normalize(&mut self) {
        if self.workspaces.is_empty() {
            self.workspaces
                .push(Workspace::new("Space", "#8b8b93", "folder"));
        }
        if !self
            .workspaces
            .iter()
            .any(|workspace| workspace.id == self.active_workspace)
        {
            self.active_workspace = self.workspaces[0].id;
        }
        let valid_workspaces: HashSet<_> = self
            .workspaces
            .iter()
            .map(|workspace| workspace.id)
            .collect();
        let fallback_workspace = self.active_workspace;
        let mut seen_tabs = HashSet::new();
        self.tabs.retain_mut(|tab| {
            if !seen_tabs.insert(tab.id) {
                return false;
            }
            if !valid_workspaces.contains(&tab.workspace) {
                tab.workspace = fallback_workspace;
            }
            if !tab.zoom.is_finite() || tab.zoom <= 0.0 {
                tab.zoom = 1.0;
            }
            true
        });
        if let Some(workspace) = self
            .active_tab
            .and_then(|id| self.tab(id).map(|tab| tab.workspace))
        {
            self.active_workspace = workspace;
        } else {
            self.active_tab = self
                .workspace_tabs(self.active_workspace)
                .last()
                .map(|tab| tab.id);
        }

        let live_ids: HashSet<_> = self.tabs.iter().map(|tab| tab.id).collect();
        let mut closed_ids = HashSet::new();
        self.closed.retain_mut(|closed| {
            closed_ids.insert(closed.tab.id)
                && !live_ids.contains(&closed.tab.id)
                && valid_workspaces.contains(&closed.tab.workspace)
        });
        if self.closed.len() > MAX_CLOSED_TABS {
            let excess = self.closed.len() - MAX_CLOSED_TABS;
            self.closed.drain(..excess);
        }

        let mut seen_bookmarks = HashSet::new();
        let mut seen_bookmark_ids = HashSet::new();
        let now = unix_now();
        self.bookmarks.retain_mut(|bookmark| {
            if bookmark.url.trim().is_empty()
                || !seen_bookmarks.insert(canonical_history_key(&bookmark.url))
            {
                return false;
            }
            if bookmark.id.trim().is_empty() || !seen_bookmark_ids.insert(bookmark.id.clone()) {
                bookmark.id = Uuid::new_v4().to_string();
                seen_bookmark_ids.insert(bookmark.id.clone());
            }
            if bookmark.title.trim().is_empty() {
                bookmark.title = bookmark.url.clone();
            }
            if bookmark.folder.trim().is_empty() {
                bookmark.folder = "Bookmarks".into();
            }
            if bookmark.created_unix <= 0 {
                bookmark.created_unix = now;
            }
            if bookmark.updated_unix <= 0 {
                bookmark.updated_unix = bookmark.created_unix;
            }
            true
        });

        self.settings
            .permission_overrides
            .retain(|key, _| valid_permission_override_key(key));
        // Older/corrupted settings could store a display label or a value from a
        // broken select plumbing path (for example the literal "order"). Keep
        // custom valid templates from imports, but repair invalid entries so a
        // plain search can never navigate to a non-template string.
        if !is_valid_search_engine_template(&self.settings.search_engine) {
            self.settings.search_engine = DEFAULT_SEARCH_ENGINE.into();
        }

        let entries = std::mem::take(&mut self.history);
        self.history_index.clear();
        for entry in entries {
            if !entry.private {
                self.add_history(entry.url, entry.title, entry.timestamp_unix, entry.private);
            }
        }

        let tab_workspaces: HashMap<_, _> = self
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.workspace))
            .collect();
        let groups = std::mem::take(&mut self.split_groups);
        let mut used_in_groups = HashSet::new();
        for mut group in groups {
            let mut workspace = None;
            let mut seen_in_group = HashSet::new();
            let mut tabs = Vec::new();
            let mut ratios = Vec::new();
            for (index, tab_id) in group.tabs.iter().copied().enumerate() {
                let Some(tab_workspace) = tab_workspaces.get(&tab_id).copied() else {
                    continue;
                };
                if !seen_in_group.insert(tab_id) || used_in_groups.contains(&tab_id) {
                    continue;
                }
                if let Some(expected) = workspace {
                    if tab_workspace != expected {
                        continue;
                    }
                } else {
                    workspace = Some(tab_workspace);
                }
                tabs.push(tab_id);
                if index < group.ratios.len() {
                    ratios.push(group.ratios[index]);
                }
            }
            if (2..=4).contains(&tabs.len()) {
                group.tabs = tabs;
                group.ratios = ratios;
                normalize_split_ratios(&mut group);
                used_in_groups.extend(group.tabs.iter().copied());
                self.split_groups.push(group);
            }
        }

        if !self.settings.sidebar_width.is_finite() {
            self.settings.sidebar_width = default_sidebar_width();
        }
        self.settings.sidebar_width = self.settings.sidebar_width.clamp(168.0, 320.0);
        self.validate_transient_memory();
        self.normalize_tab_groups();
    }

    /// Persisted workspace memory and scroll offsets must reference live tabs in
    /// the correct workspace and stay bounded; anything stale, deleted, relocated
    /// or excessive from an old or corrupted schema version is dropped here.
    pub fn validate_transient_memory(&mut self) {
        let tab_workspace: HashMap<_, _> = self
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.workspace))
            .collect();
        self.workspace_last_active.retain(|workspace, tab| {
            tab_workspace
                .get(tab)
                .is_some_and(|owner| owner == workspace)
        });
        self.scroll_offsets.retain(|tab, (x, y, url)| {
            tab_workspace.contains_key(tab)
                && x.is_finite()
                && y.is_finite()
                && x.abs() <= 1_000_000.0
                && y.abs() <= 1_000_000.0
                && url.len() <= 4096
        });
        if self.workspace_last_active.len() > MAX_WORKSPACE_MEMORY {
            let mut keys: Vec<_> = self.workspace_last_active.keys().copied().collect();
            keys.sort_by_key(|id| id.0);
            for key in keys.split_off(MAX_WORKSPACE_MEMORY) {
                self.workspace_last_active.remove(&key);
            }
        }
        if self.scroll_offsets.len() > MAX_SCROLL_OFFSETS {
            let mut keys: Vec<_> = self.scroll_offsets.keys().copied().collect();
            keys.sort_by_key(|id| id.0);
            for key in keys.split_off(MAX_SCROLL_OFFSETS) {
                self.scroll_offsets.remove(&key);
            }
        }
    }

    /// Removes every transient-memory entry that references a tab no longer
    /// present; used after private tabs are stripped before writing to disk so
    /// no private tab state ever reaches the session file.
    pub fn purge_memory_for_missing_tabs(&mut self) {
        let live: HashSet<_> = self.tabs.iter().map(|tab| tab.id).collect();
        self.scroll_offsets.retain(|tab, _| live.contains(tab));
        self.workspace_last_active
            .retain(|_, tab| live.contains(tab));
    }

    pub fn search_tabs(&self, query: &str) -> Vec<&Tab> {
        let query = query.to_lowercase();
        self.tabs
            .iter()
            .filter(|tab| {
                query.is_empty()
                    || tab.title.to_lowercase().contains(&query)
                    || tab.url.to_lowercase().contains(&query)
            })
            .collect()
    }
}

fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_secs().min(i64::MAX as u64) as i64)
        .unwrap_or(0)
}

fn valid_library_url(url: &str) -> bool {
    if url.len() > 4096 || url.chars().any(char::is_control) {
        return false;
    }
    url::Url::parse(url)
        .map(|parsed| matches!(parsed.scheme(), "http" | "https"))
        .unwrap_or(false)
}

fn canonical_history_key(url: &str) -> String {
    url::Url::parse(url)
        .map(|parsed| parsed.as_str().to_owned())
        .unwrap_or_else(|_| url.trim().to_owned())
}

fn normalize_split_ratios(group: &mut SplitGroup) {
    let len = group.tabs.len();
    if len == 0 {
        group.ratios.clear();
        return;
    }
    let valid = group.ratios.len() == len
        && group
            .ratios
            .iter()
            .all(|ratio| ratio.is_finite() && *ratio > 0.0);
    if !valid {
        group.ratios = vec![1.0 / len as f32; len];
        return;
    }
    let sum: f32 = group.ratios.iter().sum();
    if !sum.is_finite() || sum <= 0.0 {
        group.ratios = vec![1.0 / len as f32; len];
    } else {
        for ratio in &mut group.ratios {
            *ratio /= sum;
        }
    }
}

fn valid_workspace_color(value: &str) -> bool {
    let hex = value.trim().strip_prefix('#').unwrap_or(value.trim());
    hex.len() == 6 && hex.bytes().all(|byte| byte.is_ascii_hexdigit())
}

fn valid_workspace_icon(value: &str) -> bool {
    matches!(
        value,
        "folder" | "layers" | "rocket" | "book" | "code" | "home" | "star" | "briefcase"
    )
}

fn valid_permission_override_key(key: &str) -> bool {
    if key.len() > 300 || key.chars().any(char::is_control) {
        return false;
    }
    let Some((feature, origin)) = key.split_once(':') else {
        return false;
    };
    if !matches!(
        feature,
        "camera" | "microphone" | "geolocation" | "notifications"
    ) {
        return false;
    }
    let Ok(url) = url::Url::parse(origin) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.host_str().is_some()
        && url.port_or_known_default().is_some()
}

pub fn normalize_url_or_search(input: &str, search_engine: &str) -> String {
    let input = input.trim();
    if input.is_empty() {
        return "about:blank".into();
    }
    if input == "about:blank"
        || input.starts_with("about:")
        || input.starts_with("data:")
        || input.starts_with("file://")
    {
        return input.into();
    }
    if let Ok(url) = url::Url::parse(input) {
        if matches!(url.scheme(), "javascript" | "vbscript") {
            return "about:blank".into();
        }
        return url.to_string();
    }
    let looks_like_host = !input.contains(' ')
        && input.contains('.')
        && !input.starts_with('.')
        && !input.ends_with('.');
    if looks_like_host {
        return format!("https://{input}");
    }
    search_engine.replace("%s", &urlencoding_encode(input))
}

pub fn urlencoding_encode(input: &str) -> String {
    input
        .bytes()
        .map(|byte| match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                (byte as char).to_string()
            }
            b' ' => "+".into(),
            _ => format!("%{byte:02X}"),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tab_close_and_reopen_restores_position() {
        let mut state = BrowserState::default();
        let first = state.new_tab("https://example.com", false);
        let second = state.new_tab("https://example.org", false);
        assert_eq!(state.close_tab(first).map(|tab| tab.id), Some(first));
        assert_eq!(state.active_tab, Some(second));
        assert_eq!(state.reopen_closed_tab(), Some(first));
        assert_eq!(state.tabs[0].id, first);
    }

    #[test]
    fn normalize_repairs_invalid_search_engine_template() {
        let mut state = BrowserState::default();
        state.settings.search_engine = "order".into();
        state.normalize();
        assert_eq!(state.settings.search_engine, DEFAULT_SEARCH_ENGINE);

        state.settings.search_engine = "https://search.example/?q=%s".into();
        state.normalize();
        assert_eq!(state.settings.search_engine, "https://search.example/?q=%s");
    }

    #[test]
    fn search_engine_template_validation_rejects_scripts_and_missing_placeholder() {
        assert!(is_valid_search_engine_template(DEFAULT_SEARCH_ENGINE));
        assert!(!is_valid_search_engine_template("order"));
        assert!(!is_valid_search_engine_template("javascript:alert(1)"));
        assert!(!is_valid_search_engine_template(
            "https://example.test/search"
        ));
        assert!(!is_valid_search_engine_template("file:///tmp/%s"));
    }

    #[test]
    fn split_is_limited_to_four() {
        let ids = (0..5).map(|_| TabId::new()).collect::<Vec<_>>();
        assert!(SplitGroup::new(ids[..2].to_vec(), SplitLayout::Horizontal).is_some());
        assert!(SplitGroup::new(ids[..4].to_vec(), SplitLayout::Grid).is_some());
        assert!(SplitGroup::new(ids, SplitLayout::Grid).is_none());
    }

    #[test]
    fn closed_tabs_evict_oldest_and_reopen_newest() {
        let mut state = BrowserState::default();
        let ids = (0..51)
            .map(|index| state.new_tab(format!("https://example.test/{index}"), false))
            .collect::<Vec<_>>();
        for id in &ids {
            state.close_tab(*id);
        }
        assert_eq!(state.closed.len(), 50);
        assert!(!state.closed.iter().any(|closed| closed.tab.id == ids[0]));
        assert_eq!(state.reopen_closed_tab(), Some(ids[50]));
    }

    #[test]
    fn history_evicts_oldest_and_keeps_latest() {
        let mut state = BrowserState::default();
        for index in 0..20_001 {
            state.add_history(
                format!("https://example.test/{index}"),
                format!("page {index}"),
                index,
                false,
            );
        }
        assert_eq!(state.history.len(), 20_000);
        assert_eq!(state.history.first().unwrap().url, "https://example.test/1");
        assert_eq!(
            state.history.last().unwrap().url,
            "https://example.test/20000"
        );
    }

    #[test]
    fn split_rejects_duplicate_unknown_or_cross_workspace_tabs() {
        let mut state = BrowserState::default();
        let first = state.new_tab("https://one.test", false);
        let second = state.new_tab("https://two.test", false);
        let other_workspace = state.add_workspace("Other", "#888888", "folder");
        let third = state.new_tab("https://three.test", false);
        assert_eq!(state.tab(third).unwrap().workspace, other_workspace);
        assert!(
            state
                .split_tabs(vec![first, first], SplitLayout::Horizontal)
                .is_none()
        );
        assert!(
            state
                .split_tabs(vec![first, TabId::new()], SplitLayout::Horizontal)
                .is_none()
        );
        assert!(
            state
                .split_tabs(vec![first, third], SplitLayout::Horizontal)
                .is_none()
        );
        assert!(
            state
                .split_tabs(vec![first, second], SplitLayout::Horizontal)
                .is_some()
        );
    }

    #[test]
    fn new_empty_split_tab_pairs_blank_with_active_in_private_context() {
        let mut state = BrowserState::default();
        let active = state.new_tab("http://fixture.test/one", true);
        let (blank, group) = state
            .new_empty_split_tab(active, SplitLayout::Horizontal)
            .expect("empty split created");
        let blank_tab = state.tab(blank).expect("blank tab exists");
        assert_eq!(blank_tab.url, "about:blank");
        assert!(blank_tab.private);
        assert_eq!(blank_tab.workspace, state.tab(active).unwrap().workspace);
        assert_eq!(state.active_tab, Some(blank));
        let group = state
            .split_groups
            .iter()
            .find(|item| item.id == group)
            .expect("split group exists");
        assert_eq!(group.tabs, vec![active, blank]);
        assert_eq!(group.layout, SplitLayout::Horizontal);
    }

    #[test]
    fn new_empty_split_tab_extends_existing_group_to_four_without_ghosts() {
        let mut state = BrowserState::default();
        let active = state.new_tab("http://fixture.test/active", false);
        let other = state.new_tab("http://fixture.test/other", false);
        state
            .split_tabs(vec![active, other], SplitLayout::Vertical)
            .expect("initial split created");
        assert!(state.update_split_ratios(&state.split_groups[0].id.clone(), vec![3.0, 1.0]));

        let (first_blank, group) = state
            .new_empty_split_tab(active, SplitLayout::Horizontal)
            .expect("first empty pane created");
        assert_eq!(state.split_groups.len(), 1);
        let group_ref = state
            .split_groups
            .iter()
            .find(|item| item.id == group)
            .expect("split group exists");
        assert_eq!(group_ref.tabs, vec![active, first_blank, other]);
        assert_eq!(group_ref.layout, SplitLayout::Vertical);
        for ratio in &group_ref.ratios {
            assert!((ratio - 1.0 / 3.0).abs() < 0.001);
        }

        let (_second_blank, _) = state
            .new_empty_split_tab(active, SplitLayout::Horizontal)
            .expect("fourth empty pane created");
        assert_eq!(state.split_groups[0].tabs.len(), 4);
        let tab_count = state.tabs.len();
        assert!(
            state
                .new_empty_split_tab(active, SplitLayout::Horizontal)
                .is_none()
        );
        assert_eq!(state.tabs.len(), tab_count);
        assert_eq!(state.split_groups[0].tabs.len(), 4);
    }

    #[test]
    fn new_empty_split_tab_rejects_missing_or_cross_workspace_active_without_tab() {
        let mut state = BrowserState::default();
        let active = state.new_tab("http://fixture.test/active", false);
        assert!(
            state
                .new_empty_split_tab(TabId::new(), SplitLayout::Horizontal)
                .is_none()
        );
        let other_workspace = state.add_workspace("Other", "#888888", "folder");
        assert_eq!(state.active_workspace, other_workspace);
        let tab_count = state.tabs.len();
        assert!(
            state
                .new_empty_split_tab(active, SplitLayout::Horizontal)
                .is_none()
        );
        assert_eq!(state.tabs.len(), tab_count);
        assert!(state.split_groups.is_empty());
    }

    #[test]
    fn set_split_layout_updates_member_and_normalizes() {
        let mut state = BrowserState::default();
        let first = state.new_tab("http://a.test/", false);
        let second = state.new_tab("http://b.test/", false);
        let group = state
            .split_tabs(vec![first, second], SplitLayout::Horizontal)
            .expect("split created");
        assert!(state.set_split_layout(first, SplitLayout::Vertical));
        let group_ref = state
            .split_groups
            .iter()
            .find(|g| g.id == group)
            .expect("group present");
        assert!(matches!(group_ref.layout, SplitLayout::Vertical));
        let sum: f32 = group_ref.ratios.iter().sum();
        assert!((sum - 1.0).abs() < 0.001, "ratios stay normalized: {sum}");
        assert!(group_ref.ratios.iter().all(|ratio| *ratio > 0.0));
        let outsider = state.new_tab("http://c.test/", false);
        assert!(!state.set_split_layout(outsider, SplitLayout::Grid));
    }

    #[test]
    fn split_ratios_are_positive_and_normalized() {
        let mut state = BrowserState::default();
        let first = state.new_tab("https://one.test", false);
        let second = state.new_tab("https://two.test", false);
        let group = state
            .split_tabs(vec![first, second], SplitLayout::Horizontal)
            .unwrap();
        assert!(!state.update_split_ratios(&group, vec![0.0, 1.0]));
        assert!(!state.update_split_ratios(&group, vec![f32::NAN, 1.0]));
        assert!(state.update_split_ratios(&group, vec![3.0, 1.0]));
        let ratios = &state.split_groups[0].ratios;
        assert!((ratios[0] - 0.75).abs() < 0.0001);
        assert!((ratios.iter().sum::<f32>() - 1.0).abs() < 0.0001);
    }

    #[test]
    fn close_tab_normalizes_split_and_workspace_fallback() {
        let mut state = BrowserState::default();
        let first = state.new_tab("https://one.test", false);
        let second = state.new_tab("https://two.test", false);
        let group = state
            .split_tabs(vec![first, second], SplitLayout::Horizontal)
            .unwrap();
        state.update_split_ratios(&group, vec![3.0, 1.0]);
        state.select_tab(first);
        state.close_tab(first);
        assert!(state.split_groups.is_empty());

        let default_workspace = state.workspaces[0].id;
        let other_workspace = state.add_workspace("Other", "#888888", "folder");
        let other_tab = state.new_tab("https://other.test", false);
        assert_eq!(state.tab(other_tab).unwrap().workspace, other_workspace);
        state.active_workspace = default_workspace;
        state.active_tab = Some(other_tab);
        state.close_tab(other_tab);
        if let Some(active) = state.active_tab.and_then(|id| state.tab(id)) {
            assert_eq!(active.workspace, state.active_workspace);
        }
    }

    #[test]
    fn canonical_history_dedup_keeps_latest_position_and_title() {
        let mut state = BrowserState::default();
        state.add_history("https://example.test", "Example", 10, false);
        state.add_history("https://example.test/", "", 20, false);
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.history[0].title, "Example");
        assert_eq!(state.history[0].timestamp_unix, 20);
    }

    #[test]
    fn normalize_repairs_unknown_ids_private_history_and_split_ratios() {
        let mut state = BrowserState::default();
        let first = state.new_tab("https://one.test", false);
        let second = state.new_tab("https://two.test", false);
        let unknown_tab = TabId::new();
        state.active_tab = Some(unknown_tab);
        state.active_workspace = WorkspaceId::new();
        state.split_groups.push(SplitGroup {
            id: "broken".into(),
            tabs: vec![first, unknown_tab, first, second],
            ratios: vec![f32::NAN, 0.5, 0.5, 0.5],
            layout: SplitLayout::Horizontal,
        });
        state.closed.push(ClosedTab {
            tab: state.tab(first).unwrap().clone(),
            position: 0,
        });
        state.history.push(HistoryEntry {
            url: "https://private.test".into(),
            title: "private".into(),
            timestamp_unix: 1,
            private: true,
        });
        state.settings.permission_overrides.insert(
            "geolocation:https://valid.test:443".into(),
            PermissionDecision::Allow,
        );
        state
            .settings
            .permission_overrides
            .insert("geolocation:valid.test".into(), PermissionDecision::Allow);
        state.settings.permission_overrides.insert(
            "evil:https://valid.test:443".into(),
            PermissionDecision::Allow,
        );
        state.normalize();
        assert!(
            state
                .workspaces
                .iter()
                .any(|workspace| workspace.id == state.active_workspace)
        );
        assert_ne!(state.active_tab, Some(unknown_tab));
        assert_eq!(state.split_groups.len(), 1);
        assert_eq!(state.split_groups[0].tabs, vec![first, second]);
        assert_eq!(state.split_groups[0].ratios.len(), 2);
        assert!((state.split_groups[0].ratios.iter().sum::<f32>() - 1.0).abs() < 0.0001);
        assert!(state.closed.is_empty());
        assert_eq!(state.settings.permission_overrides.len(), 1);
        assert!(
            state
                .settings
                .permission_overrides
                .contains_key("geolocation:https://valid.test:443")
        );
        assert!(state.history.iter().all(|entry| !entry.private));
    }

    fn assert_state_invariants(state: &BrowserState) {
        if let Some(active) = state.active_tab {
            let tab = state.tab(active).expect("active tab exists");
            assert_eq!(tab.workspace, state.active_workspace);
        }
        assert!(state.closed.len() <= MAX_CLOSED_TABS);
        assert!(state.history.len() <= MAX_HISTORY_ENTRIES);
        assert!(state.history.iter().all(|entry| !entry.private));
        let mut split_ids = HashSet::new();
        for group in &state.split_groups {
            assert!((2..=4).contains(&group.tabs.len()));
            assert_eq!(group.tabs.len(), group.ratios.len());
            assert!(
                group
                    .ratios
                    .iter()
                    .all(|ratio| ratio.is_finite() && *ratio > 0.0)
            );
            assert!((group.ratios.iter().sum::<f32>() - 1.0).abs() < 0.001);
            let workspace = state
                .tab(group.tabs[0])
                .expect("split tab exists")
                .workspace;
            for id in &group.tabs {
                assert!(split_ids.insert(*id));
                assert_eq!(
                    state.tab(*id).expect("split tab exists").workspace,
                    workspace
                );
            }
        }
    }

    #[test]
    fn deterministic_close_move_reopen_unsplit_regression_sequence() {
        let mut state = BrowserState::default();
        let mut ids = (0..8)
            .map(|index| state.new_tab(format!("https://example.test/{index}"), false))
            .collect::<Vec<_>>();
        let mut seed = 0x5eed_u64;
        let mut random = move || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            (seed >> 32) as usize
        };
        for step in 0..500 {
            match random() % 7 {
                0 if !ids.is_empty() => {
                    let index = random() % ids.len();
                    let id = ids.remove(index);
                    state.close_tab(id);
                }
                1 => {
                    if let Some(id) = state.reopen_closed_tab() {
                        ids.push(id);
                    }
                }
                2 if ids.len() > 1 => {
                    let id = ids[random() % ids.len()];
                    state.move_tab(id, random() % ids.len());
                }
                3 => {
                    let workspace = state.active_workspace;
                    let pair = state
                        .workspace_tabs(workspace)
                        .take(2)
                        .map(|tab| tab.id)
                        .collect::<Vec<_>>();
                    if pair.len() == 2 {
                        state.split_tabs(pair, SplitLayout::Horizontal);
                    }
                }
                4 => {
                    if let Some(group) = state.split_groups.first().map(|group| group.id.clone()) {
                        state.unsplit(&group);
                    }
                }
                5 => {
                    if let Some(group) = state.split_groups.first().map(|group| group.id.clone()) {
                        let len = state
                            .split_groups
                            .iter()
                            .find(|item| item.id == group)
                            .map(|item| item.tabs.len())
                            .unwrap_or(0);
                        state.update_split_ratios(&group, vec![1.0; len]);
                    }
                }
                _ => {
                    state.add_history("https://example.test/repeated", "Repeated", step, false);
                }
            }
            state.normalize();
            assert_state_invariants(&state);
        }
    }

    #[test]
    fn url_or_search() {
        assert_eq!(
            normalize_url_or_search("example.com", "https://d?q=%s"),
            "https://example.com"
        );
        assert_eq!(
            normalize_url_or_search("hello world", "https://d?q=%s"),
            "https://d?q=hello+world"
        );
        assert_eq!(
            normalize_url_or_search("https://x.test/a", ""),
            "https://x.test/a"
        );
        assert_eq!(
            normalize_url_or_search("javascript:alert(1)", ""),
            "about:blank"
        );
    }

    #[test]
    fn history_title_can_be_completed_later() {
        let mut state = BrowserState::default();
        state.add_history("https://example.test", "", 10, false);
        assert!(state.update_history_title("https://example.test/", "Example"));
        assert_eq!(state.history[0].title, "Example");
        assert!(!state.update_history_title("https://missing.test", "Missing"));
    }

    #[test]
    fn scoped_history_clearing_preserves_unselected_range() {
        let mut state = BrowserState::default();
        state.add_history("https://old.test", "Old", 100, false);
        state.add_history("https://new.test", "New", 200, false);
        assert_eq!(state.clear_history_since(Some(150)), 1);
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.history[0].url, "https://old.test");
        assert!(state.history_index.contains_key("https://old.test/"));
        assert!(!state.history_index.contains_key("https://new.test/"));
        assert_eq!(state.clear_history_since(None), 1);
        assert!(state.history.is_empty());
        assert!(state.history_index.is_empty());
    }

    #[test]
    fn permission_origin_override_beats_global_default() {
        let mut state = BrowserState::default();
        state.settings.geolocation = PermissionDecision::Deny;
        assert_eq!(
            state.permission_decision("https://one.test:443", "geolocation"),
            PermissionDecision::Deny
        );
        state.set_permission_decision(
            "https://one.test:443",
            "geolocation",
            PermissionDecision::Allow,
        );
        assert_eq!(
            state.permission_decision("https://one.test:443", "geolocation"),
            PermissionDecision::Allow
        );
        assert_eq!(
            state.permission_decision("https://other.test:443", "geolocation"),
            PermissionDecision::Deny
        );
        state.set_permission_decision(
            "http://example.test:8080",
            "notifications",
            PermissionDecision::Allow,
        );
        assert_eq!(
            state.permission_decision("http://example.test:8080", "notifications"),
            PermissionDecision::Allow
        );
        assert_eq!(
            state.permission_decision("http://example.test:8081", "notifications"),
            PermissionDecision::Ask
        );
    }

    #[test]
    fn private_history_is_not_recorded() {
        let mut state = BrowserState::default();
        state.add_history("https://secret", "secret", 0, true);
        assert!(state.history.is_empty());
    }
    #[test]
    fn missing_lifecycle_defaults_to_loaded_for_session_migration() {
        let tab: Tab = serde_json::from_value(serde_json::json!({
            "id": TabId::new(),
            "workspace": WorkspaceId::new(),
            "url": "https://example.test",
            "title": "example",
            "favicon": null,
            "pinned": false,
            "essential": false,
            "group": null,
            "private": false,
            "load": null,
            "zoom": 1.0
        }))
        .expect("migrate tab without lifecycle");
        assert_eq!(tab.lifecycle, TabLifecycle::Loaded);
    }

    #[test]
    fn missing_hibernate_setting_migrates_to_off() {
        // Settings written before the opt-in existed must not silently enable a
        // feature that closes and reloads pages.
        let mut value = serde_json::to_value(BrowserSettings::default()).unwrap();
        value
            .as_object_mut()
            .unwrap()
            .remove("hibernate_inactive_tabs");
        let settings: BrowserSettings = serde_json::from_value(value)
            .expect("migrate settings without hibernate_inactive_tabs");
        assert!(!settings.hibernate_inactive_tabs);
    }

    #[test]
    fn explicit_hibernate_opt_in_round_trips() {
        let mut settings = BrowserSettings::default();
        assert!(!settings.hibernate_inactive_tabs, "default must be off");
        settings.hibernate_inactive_tabs = true;
        let json = serde_json::to_string(&settings).unwrap();
        let restored: BrowserSettings = serde_json::from_str(&json).unwrap();
        assert!(restored.hibernate_inactive_tabs);
    }

    #[test]
    fn tab_groups_create_rename_assign_ungroup_lifecycle() {
        let mut state = BrowserState::default();
        let workspace = state.active_workspace;
        let tab_a = state.new_tab("https://a.test", false);
        let tab_b = state.new_tab("https://b.test", false);
        let group = state
            .create_group(workspace, "Research")
            .expect("create group");
        assert!(state.assign_tab_to_group(tab_a, &group));
        assert!(state.assign_tab_to_group(tab_b, &group));
        assert_eq!(state.group_member_count(&group), 2);
        assert!(state.rename_group(&group, " Papers "));
        assert_eq!(state.group(&group).unwrap().name, "Papers");
        assert!(!state.rename_group(&group, "   "), "empty rename rejected");
        // Ungroup never closes pages.
        assert!(state.ungroup(&group));
        assert!(state.tab(tab_a).is_some() && state.tab(tab_b).is_some());
        assert!(state.tab(tab_a).unwrap().group.is_none());
        assert_eq!(state.group_member_count(&group), 0);
        assert!(state.group(&group).is_none());
    }

    #[test]
    fn tab_groups_reject_pinned_essential_and_cross_workspace() {
        let mut state = BrowserState::default();
        let workspace = state.active_workspace;
        let tab = state.new_tab("https://a.test", false);
        let group = state.create_group(workspace, "G").unwrap();
        state.toggle_pinned(tab);
        assert!(!state.assign_tab_to_group(tab, &group), "pinned excluded");
        state.toggle_pinned(tab);
        state.toggle_essential(tab);
        assert!(
            !state.assign_tab_to_group(tab, &group),
            "essential excluded"
        );
        // Cross-workspace assignment rejected.
        state
            .workspaces
            .push(Workspace::new("Other", "#fff", "folder"));
        let other_ws = state.workspaces[1].id;
        let other_group = state.create_group(other_ws, "O").unwrap();
        assert!(
            !state.assign_tab_to_group(tab, &other_group),
            "cross-workspace rejected"
        );
    }

    #[test]
    fn tab_groups_pinning_moving_and_normalize_clear_membership() {
        let mut state = BrowserState::default();
        let workspace = state.active_workspace;
        let tab = state.new_tab("https://a.test", false);
        let group = state.create_group(workspace, "G").unwrap();
        assert!(state.assign_tab_to_group(tab, &group));
        // Pinning removes membership.
        state.toggle_pinned(tab);
        assert!(state.tab(tab).unwrap().group.is_none());
        state.toggle_pinned(tab);
        assert!(state.assign_tab_to_group(tab, &group));
        // Moving workspaces removes membership.
        state
            .workspaces
            .push(Workspace::new("Other", "#fff", "folder"));
        let other = state.workspaces[1].id;
        assert!(state.move_tab_to_workspace(tab, other));
        assert!(state.tab(tab).unwrap().group.is_none());
        // Normalize drops dangling refs, unknown groups and unknown workspaces.
        state.tab_mut(tab).unwrap().group = Some("missing-group".into());
        state.tab_groups.push(TabGroup {
            id: "orphan".into(),
            workspace: WorkspaceId::new(),
            name: "orphan".into(),
            collapsed: false,
        });
        state.normalize_tab_groups();
        assert!(
            state.tab(tab).unwrap().group.is_none(),
            "dangling ref cleared"
        );
        assert!(
            state.group("orphan").is_none(),
            "group in unknown workspace dropped"
        );
    }

    #[test]
    fn tab_groups_close_undo_and_migration() {
        let mut state = BrowserState::default();
        let workspace = state.active_workspace;
        let tab = state.new_tab("https://a.test", false);
        let group = state.create_group(workspace, "G").unwrap();
        assert!(state.assign_tab_to_group(tab, &group));
        // Closing the page never closes the group entity; undo restores membership.
        state.close_tab(tab);
        assert!(state.group(&group).is_some(), "group survives member close");
        let reopened = state.reopen_closed_tab().expect("undo close");
        assert_eq!(reopened, tab);
        assert_eq!(
            state.tab(tab).unwrap().group.as_deref(),
            Some(group.as_str()),
            "undo restores membership while group exists"
        );
        // Migration: sessions without tab_groups deserialize with empty list.
        let mut value = serde_json::to_value(&state).unwrap();
        value.as_object_mut().unwrap().remove("tab_groups");
        let migrated: BrowserState =
            serde_json::from_value(value).expect("migrate without tab_groups");
        assert!(migrated.tab_groups.is_empty());
        // Serialized round trip keeps stable group IDs and collapse state.
        state.set_group_collapsed(&group, true);
        let json = serde_json::to_string(&state).unwrap();
        let restored: BrowserState = serde_json::from_str(&json).unwrap();
        assert_eq!(restored.tab_groups.len(), 1);
        assert_eq!(restored.tab_groups[0].id, group);
        assert!(restored.tab_groups[0].collapsed);
    }

    #[test]
    fn tab_groups_collapse_auto_expands_for_member() {
        let mut state = BrowserState::default();
        let workspace = state.active_workspace;
        let tab = state.new_tab("https://a.test", false);
        let group = state.create_group(workspace, "G").unwrap();
        assert!(state.assign_tab_to_group(tab, &group));
        state.set_group_collapsed(&group, true);
        assert!(state.group(&group).unwrap().collapsed);
        state.ensure_group_expanded_for_tab(tab);
        assert!(
            !state.group(&group).unwrap().collapsed,
            "selecting member expands"
        );
    }
    #[test]
    fn session_without_transient_memory_migrates_to_empty() {
        // Schema migration: a session written before workspace memory and scroll
        // offsets existed must decode with empty defaults instead of failing.
        let mut state = BrowserState::default();
        let tab = state.new_tab("https://example.test/a", false);
        let json = serde_json::to_string(&state).expect("serialize");
        let mut value: serde_json::Value = serde_json::from_str(&json).expect("parse");
        value
            .as_object_mut()
            .expect("object")
            .remove("workspace_last_active");
        value
            .as_object_mut()
            .expect("object")
            .remove("scroll_offsets");
        let decoded: BrowserState =
            serde_json::from_str(&serde_json::to_string(&value).expect("re-serialize"))
                .expect("decode old schema");
        assert!(decoded.workspace_last_active.is_empty());
        assert!(decoded.scroll_offsets.is_empty());
        assert!(decoded.tabs.iter().any(|item| item.id == tab));
    }

    #[test]
    fn workspace_memory_validation_drops_stale_and_cross_workspace() {
        let mut state = BrowserState::default();
        let workspace_a = state.active_workspace;
        let tab_a = state.new_tab("https://example.test/a", false);
        state
            .workspaces
            .push(Workspace::new("Space 2", "#778899", "folder"));
        let workspace_b = state.workspaces[1].id;
        // valid entry survives
        state.workspace_last_active.insert(workspace_a, tab_a);
        // stale tab id dropped
        state
            .workspace_last_active
            .insert(workspace_b, TabId::new());
        // cross-workspace target dropped
        let other = state.new_tab("https://example.test/b", false);
        state.workspace_last_active.insert(workspace_b, other);
        state.validate_transient_memory();
        assert_eq!(state.workspace_last_active.get(&workspace_a), Some(&tab_a));
        assert!(!state.workspace_last_active.contains_key(&workspace_b));
    }

    #[test]
    fn scroll_offsets_validate_finite_and_live() {
        let mut state = BrowserState::default();
        let tab = state.new_tab("https://example.test/a", false);
        state
            .scroll_offsets
            .insert(tab, (120.0, 480.0, "https://example.test/a".into()));
        // missing tab dropped
        state
            .scroll_offsets
            .insert(TabId::new(), (1.0, 1.0, "https://example.test".into()));
        // non-finite dropped
        state
            .scroll_offsets
            .insert(tab, (f64::NAN, 0.0, "https://example.test/a".into()));
        state.validate_transient_memory();
        assert!(state.scroll_offsets.is_empty());
        // valid entry survives
        state
            .scroll_offsets
            .insert(tab, (120.0, 480.0, "https://example.test/a".into()));
        state.validate_transient_memory();
        assert_eq!(
            state.scroll_offsets.get(&tab),
            Some(&(120.0, 480.0, "https://example.test/a".into()))
        );
    }

    #[test]
    fn purge_memory_for_missing_tabs_removes_private_references() {
        let mut state = BrowserState::default();
        let public = state.new_tab("https://example.test/public", false);
        let private = state.new_tab("https://example.test/private", true);
        let workspace = state.active_workspace;
        state.workspace_last_active.insert(workspace, private);
        state
            .scroll_offsets
            .insert(private, (0.0, 50.0, "https://example.test/private".into()));
        state
            .scroll_offsets
            .insert(public, (0.0, 10.0, "https://example.test/public".into()));
        // simulate the pre-write strip of private tabs
        state.tabs.retain(|tab| !tab.private);
        state.purge_memory_for_missing_tabs();
        assert!(state.scroll_offsets.contains_key(&public));
        assert!(!state.scroll_offsets.contains_key(&private));
        assert!(state.workspace_last_active.is_empty());
    }

    #[test]
    fn stopped_load_state_roundtrips() {
        let mut state = BrowserState::default();
        let tab = state.new_tab("https://example.test/a", false);
        state.tab_mut(tab).expect("tab").load = Some(LoadState::Stopped);
        let json = serde_json::to_string(&state).expect("serialize");
        let decoded: BrowserState = serde_json::from_str(&json).expect("decode");
        assert!(matches!(
            decoded.tab(tab).and_then(|item| item.load.clone()),
            Some(LoadState::Stopped)
        ));
    }
    #[test]
    fn workspace_rename_trims_and_rejects_empty_names() {
        let mut state = BrowserState::default();
        let workspace = state.active_workspace;
        assert!(state.rename_workspace(workspace, "  Research  "));
        assert_eq!(state.workspaces[0].name, "Research");
        assert!(!state.rename_workspace(workspace, "   "));
    }

    #[test]
    fn workspace_delete_closes_contained_tabs_and_never_removes_last_workspace() {
        let mut state = BrowserState::default();
        let first = state.active_workspace;
        assert!(!state.delete_workspace_close_tabs(first));
        let second = state.add_workspace("Disposable", "#777777", "folder");
        let tab = state.new_tab("https://disposable.test", false);
        assert_eq!(state.tab(tab).unwrap().workspace, second);
        assert!(state.delete_workspace_close_tabs(second));
        assert!(state.tab(tab).is_none());
        assert!(
            state
                .workspaces
                .iter()
                .all(|workspace| workspace.id != second)
        );
        assert_eq!(state.active_workspace, first);
    }

    #[test]
    fn workspace_delete_restores_remembered_active_tab_in_fallback_workspace() {
        let mut state = BrowserState::default();
        let first = state.active_workspace;
        let dashboard = state.new_tab("https://dashboard.test", false);
        let blank = state.new_tab("about:blank", false);
        assert_eq!(state.active_tab, Some(blank));
        state.workspace_last_active.insert(first, dashboard);
        let second = state.add_workspace("Disposable", "#777777", "folder");
        let disposable = state.new_tab("https://disposable.test", false);
        assert_eq!(state.active_tab, Some(disposable));
        assert!(state.delete_workspace_close_tabs(second));
        assert_eq!(state.active_workspace, first);
        assert_eq!(state.active_tab, Some(dashboard));
    }

    #[test]
    fn tab_custom_label_overrides_title_and_empty_label_falls_back() {
        let mut state = BrowserState::default();
        let tab = state.new_tab("https://label.test", false);
        let item = state.tab_mut(tab).unwrap();
        item.title = "Page title".into();
        item.custom_label = Some("Research".into());
        assert_eq!(state.tab(tab).unwrap().display_title(), "Research");
        state.tab_mut(tab).unwrap().custom_label = Some(" ".into());
        assert_eq!(state.tab(tab).unwrap().display_title(), "Page title");
    }

    #[test]
    fn bookmark_edit_is_atomic_and_rejects_duplicate_canonical_url() {
        let mut state = BrowserState::default();
        let first = state
            .add_bookmark("https://one.test/", "One", "Research")
            .unwrap();
        let second = state
            .add_bookmark("https://two.test/", "Two", "Research")
            .unwrap();
        assert!(!state.update_bookmark(&second, "Changed", "https://one.test", "Archive"));
        let unchanged = state
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.id == second)
            .unwrap();
        assert_eq!(unchanged.url, "https://two.test/");
        assert_eq!(unchanged.title, "Two");
        assert_eq!(unchanged.folder, "Research");
        assert!(state.update_bookmark(&second, "Changed", "https://three.test/", "Archive"));
        let changed = state
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.id == second)
            .unwrap();
        assert_eq!(changed.id, second);
        assert_eq!(changed.title, "Changed");
        assert_eq!(changed.url, "https://three.test/");
        assert_eq!(changed.folder, "Archive");
        assert!(
            state
                .bookmark_for_url("https://one.test")
                .is_some_and(|b| b.id == first)
        );
    }

    #[test]
    fn normalize_migrates_bookmark_ids_metadata_and_duplicate_policy() {
        let mut state = BrowserState::default();
        state.bookmarks.push(Bookmark {
            id: String::new(),
            url: "https://migrated.test/".into(),
            title: String::new(),
            folder: String::new(),
            created_unix: 0,
            updated_unix: 0,
        });
        state.bookmarks.push(Bookmark {
            id: String::new(),
            url: "https://migrated.test".into(),
            title: "Duplicate".into(),
            folder: "Duplicates".into(),
            created_unix: 0,
            updated_unix: 0,
        });
        state.normalize();
        assert_eq!(state.bookmarks.len(), 1);
        let bookmark = &state.bookmarks[0];
        assert!(!bookmark.id.is_empty());
        assert_eq!(bookmark.title, bookmark.url);
        assert_eq!(bookmark.folder, "Bookmarks");
        assert!(bookmark.created_unix > 0);
        assert_eq!(bookmark.updated_unix, bookmark.created_unix);
    }

    #[test]
    fn scoped_history_deletion_removes_url_or_date_range_only() {
        let mut state = BrowserState::default();
        state.add_history("https://same.test/a", "A1", 100, false);
        state.add_history("https://same.test/a", "A2", 200, false);
        state.add_history("https://same.test/b", "B", 200, false);
        state.add_history("https://other.test/", "Other", 90_000, false);
        assert!(state.remove_history_url("https://same.test/a"));
        assert_eq!(state.history.len(), 2);
        assert_eq!(state.remove_history_range(0, 86_399), 1);
        assert_eq!(state.history.len(), 1);
        assert_eq!(state.history[0].url, "https://other.test/");
    }

    #[test]
    fn split_replacement_requires_valid_unsplit_same_context_tab() {
        let mut state = BrowserState::default();
        let first = state.new_tab("https://first.test", false);
        let blank = state.new_tab("about:blank", false);
        let replacement = state.new_tab("https://replacement.test", false);
        let other = state.new_tab("https://other.test", false);
        assert!(
            state
                .split_tabs(vec![first, blank], SplitLayout::Horizontal)
                .is_some()
        );
        assert!(!state.replace_split_tab(blank, first));
        assert!(!state.replace_split_tab(blank, blank));
        assert!(state.replace_split_tab(blank, replacement));
        let group = state.split_for_tab(first).unwrap();
        assert_eq!(group.tabs, vec![first, replacement]);
        assert!(state.tab(blank).is_some());
        assert!(state.tab(other).is_some());
    }
}
