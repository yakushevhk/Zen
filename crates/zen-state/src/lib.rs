//! Browser state independent from a web engine.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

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
    Failed(String),
    Crashed(String),
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Tab {
    pub id: TabId,
    pub workspace: WorkspaceId,
    pub url: String,
    pub title: String,
    pub favicon: Option<Vec<u8>>,
    pub pinned: bool,
    pub essential: bool,
    pub group: Option<String>,
    pub private: bool,
    pub load: Option<LoadState>,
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
            favicon: None,
            pinned: false,
            essential: false,
            group: None,
            private,
            load: None,
            zoom: 1.0,
        }
    }

    pub fn display_title(&self) -> &str {
        if self.title.trim().is_empty() {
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
    pub url: String,
    pub title: String,
    pub folder: String,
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
}

fn default_sidebar_width() -> f32 {
    244.0
}

impl Default for BrowserSettings {
    fn default() -> Self {
        Self {
            theme: ThemeMode::Dark,
            compact: CompactMode::Off,
            sidebar_right: false,
            glance_trigger: GlanceTrigger::AltClick,
            camera: PermissionDecision::Ask,
            microphone: PermissionDecision::Ask,
            geolocation: PermissionDecision::Ask,
            notifications: PermissionDecision::Ask,
            search_engine: "https://duckduckgo.com/?q=%s".into(),
            restore_session: true,
            ctrl_tab_recent: false,
            permission_overrides: HashMap::new(),
            sidebar_width: default_sidebar_width(),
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
    pub settings: BrowserSettings,
}

impl Default for BrowserState {
    fn default() -> Self {
        let workspace = Workspace::new("Default", "#8b8b93", "folder");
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
            settings: BrowserSettings::default(),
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
        self.closed.truncate(50);
        for group in &mut self.split_groups {
            group.tabs.retain(|tab_id| *tab_id != id);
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
        true
    }

    pub fn toggle_essential(&mut self, id: TabId) -> bool {
        let Some(tab) = self.tab_mut(id) else {
            return false;
        };
        tab.essential = !tab.essential;
        if tab.essential {
            tab.pinned = true;
        }
        true
    }

    pub fn permission_decision(&self, host: &str, feature: &str) -> PermissionDecision {
        self.settings
            .permission_overrides
            .get(&format!("{feature}:{host}"))
            .copied()
            .unwrap_or(PermissionDecision::Ask)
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

    pub fn split_tabs(&mut self, tabs: Vec<TabId>, layout: SplitLayout) -> Option<String> {
        let group = SplitGroup::new(tabs, layout)?;
        let id = group.id.clone();
        self.split_groups
            .retain(|existing| !existing.tabs.iter().any(|tab| group.tabs.contains(tab)));
        self.split_groups.push(group);
        Some(id)
    }

    pub fn update_split_ratios(&mut self, group_id: &str, ratios: Vec<f32>) -> bool {
        let Some(group) = self
            .split_groups
            .iter_mut()
            .find(|group| group.id == group_id)
        else {
            return false;
        };
        if ratios.len() == group.tabs.len()
            && ratios
                .iter()
                .all(|ratio| ratio.is_finite() && *ratio >= 0.0)
        {
            group.ratios = ratios;
            true
        } else {
            false
        }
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
        self.history.push(HistoryEntry {
            url: url.into(),
            title: title.into(),
            timestamp_unix,
            private,
        });
        self.history.truncate(20_000);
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
        self.bookmarks.push(Bookmark {
            url: tab.url,
            title: tab.title,
            folder: "Bookmarks".into(),
        });
        true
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
    fn split_is_limited_to_four() {
        let ids = (0..5).map(|_| TabId::new()).collect::<Vec<_>>();
        assert!(SplitGroup::new(ids[..2].to_vec(), SplitLayout::Horizontal).is_some());
        assert!(SplitGroup::new(ids[..4].to_vec(), SplitLayout::Grid).is_some());
        assert!(SplitGroup::new(ids, SplitLayout::Grid).is_none());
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
    fn private_history_is_not_recorded() {
        let mut state = BrowserState::default();
        state.add_history("https://secret", "secret", 0, true);
        assert!(state.history.is_empty());
    }
}
