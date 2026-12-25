//! Tab groups: explicit workspace-scoped entities. Groups never close pages and
//! persist until explicitly ungrouped; membership is validated against workspace,
//! pinning and privacy rules.

use serde::{Deserialize, Serialize};

use crate::{BrowserState, TabId, WorkspaceId};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TabGroup {
    pub id: String,
    pub workspace: WorkspaceId,
    pub name: String,
    #[serde(default)]
    pub collapsed: bool,
}

impl TabGroup {
    pub fn new(workspace: WorkspaceId, name: impl Into<String>) -> Self {
        Self {
            id: uuid::Uuid::new_v4().to_string(),
            workspace,
            name: name.into(),
            collapsed: false,
        }
    }
}

impl BrowserState {
    /// Creates an empty group in the given workspace. Members are assigned explicitly.
    pub fn create_group(
        &mut self,
        workspace: WorkspaceId,
        name: impl Into<String>,
    ) -> Option<String> {
        if !self.workspaces.iter().any(|item| item.id == workspace) {
            return None;
        }
        let name = name.into();
        let name = if name.trim().is_empty() {
            format!("Group {}", self.tab_groups.len() + 1)
        } else {
            name.trim().chars().take(80).collect()
        };
        let group = TabGroup::new(workspace, name);
        let id = group.id.clone();
        self.tab_groups.push(group);
        Some(id)
    }

    pub fn group(&self, id: &str) -> Option<&TabGroup> {
        self.tab_groups.iter().find(|group| group.id == id)
    }

    pub fn rename_group(&mut self, id: &str, name: impl Into<String>) -> bool {
        let name: String = name.into().trim().chars().take(80).collect();
        if name.is_empty() {
            return false;
        }
        let Some(group) = self.tab_groups.iter_mut().find(|group| group.id == id) else {
            return false;
        };
        group.name = name;
        true
    }

    /// Dissolves the group but never closes its pages: members become ungrouped tabs.
    pub fn ungroup(&mut self, id: &str) -> bool {
        if !self.tab_groups.iter().any(|group| group.id == id) {
            return false;
        }
        self.tab_groups.retain(|group| group.id != id);
        for tab in &mut self.tabs {
            if tab.group.as_deref() == Some(id) {
                tab.group = None;
            }
        }
        true
    }

    /// Assigns a tab to a group. Pinned/essential tabs are excluded because they live in
    /// the separate pinned section; cross-workspace assignment is rejected.
    pub fn assign_tab_to_group(&mut self, tab: TabId, group_id: &str) -> bool {
        let Some(group) = self.group(group_id).cloned() else {
            return false;
        };
        let Some(item) = self.tab_mut(tab) else {
            return false;
        };
        if item.workspace != group.workspace || item.pinned || item.essential {
            return false;
        }
        item.group = Some(group.id.clone());
        true
    }

    pub fn remove_tab_from_group(&mut self, tab: TabId) -> bool {
        let Some(item) = self.tab_mut(tab) else {
            return false;
        };
        if item.group.is_none() {
            return false;
        }
        item.group = None;
        true
    }

    pub fn set_group_collapsed(&mut self, id: &str, collapsed: bool) -> bool {
        let Some(group) = self.tab_groups.iter_mut().find(|group| group.id == id) else {
            return false;
        };
        group.collapsed = collapsed;
        true
    }

    pub fn toggle_group_collapsed(&mut self, id: &str) -> bool {
        let Some(group) = self.tab_groups.iter_mut().find(|group| group.id == id) else {
            return false;
        };
        group.collapsed = !group.collapsed;
        true
    }

    /// Selecting or activating a collapsed member always expands its group: the active
    /// or a visible split tab must never be hidden.
    pub fn ensure_group_expanded_for_tab(&mut self, tab: TabId) {
        let Some(group_id) = self.tab(tab).and_then(|tab| tab.group.clone()) else {
            return;
        };
        self.set_group_collapsed(&group_id, false);
    }

    /// Count of current members; used by headers and tests.
    pub fn group_member_count(&self, id: &str) -> usize {
        self.tabs
            .iter()
            .filter(|tab| tab.group.as_deref() == Some(id))
            .count()
    }

    /// Validation used by normalize/import: drops dangling member refs, cross-workspace
    /// membership, pinned/essential membership and groups in unknown workspaces.
    pub fn normalize_tab_groups(&mut self) {
        let valid_workspaces: std::collections::HashSet<_> = self
            .workspaces
            .iter()
            .map(|workspace| workspace.id)
            .collect();
        self.tab_groups
            .retain(|group| valid_workspaces.contains(&group.workspace));
        let mut seen = std::collections::HashSet::new();
        self.tab_groups
            .retain(|group| seen.insert(group.id.clone()));
        let valid_groups: std::collections::HashSet<String> = self
            .tab_groups
            .iter()
            .map(|group| group.id.clone())
            .collect();
        let group_workspaces: std::collections::HashMap<String, WorkspaceId> = self
            .tab_groups
            .iter()
            .map(|group| (group.id.clone(), group.workspace))
            .collect();
        for tab in &mut self.tabs {
            if let Some(group_id) = tab.group.clone() {
                let valid = valid_groups.contains(&group_id)
                    && group_workspaces.get(&group_id) == Some(&tab.workspace)
                    && !tab.pinned
                    && !tab.essential;
                if !valid {
                    tab.group = None;
                }
            }
        }
    }
}
