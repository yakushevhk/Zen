//! Persistent browser profiles and session storage.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use zen_state::BrowserState;

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub root: PathBuf,
    pub private: bool,
}

impl Profile {
    pub fn default_root() -> PathBuf {
        if let Ok(root) = std::env::var("ZEN_BROWSER_PROFILE_ROOT") {
            return PathBuf::from(root);
        }
        let home = std::env::var_os("HOME")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        home.join(".local/share/zen-rust-browser")
    }

    pub fn open(name: &str) -> Result<Self> {
        let safe = sanitize_name(name);
        let root = Self::default_root().join(&safe);
        fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Self {
            name: safe,
            root,
            private: false,
        })
    }

    pub fn private() -> Result<Self> {
        let root = std::env::temp_dir().join(format!("zen-private-{}", std::process::id()));
        if root.exists() {
            fs::remove_dir_all(&root).with_context(|| format!("clearing {}", root.display()))?;
        }
        fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        Ok(Self {
            name: "private".into(),
            root,
            private: true,
        })
    }

    pub fn engine_config_dir(&self) -> PathBuf {
        self.root.join("engine")
    }

    pub fn session_path(&self) -> PathBuf {
        self.root.join("session.json")
    }

    pub fn clean_shutdown_path(&self) -> PathBuf {
        self.root.join("clean-shutdown")
    }

    pub fn export_path(&self) -> PathBuf {
        self.root.join("export.json")
    }

    pub fn prepare_engine_dir(&self) -> Result<PathBuf> {
        let dir = self.engine_config_dir();
        fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(dir)
    }

    pub fn mark_started(&self) -> Result<bool> {
        let crashed = self.clean_shutdown_path().exists();
        if self.private {
            return Ok(false);
        }
        fs::write(self.clean_shutdown_path(), b"running").context("marking browser startup")?;
        Ok(crashed)
    }

    pub fn mark_clean_shutdown(&self) {
        let _ = fs::remove_file(self.clean_shutdown_path());
    }

    pub fn load_session(&self) -> Result<Option<BrowserState>> {
        if self.private {
            return Ok(None);
        }
        let path = self.session_path();
        if !path.exists() {
            return Ok(None);
        }
        let bytes = fs::read(&path).with_context(|| format!("reading {}", path.display()))?;
        let mut state: BrowserState = serde_json::from_slice(&bytes)
            .with_context(|| format!("decoding {}", path.display()))?;
        state.normalize();
        Ok(Some(state))
    }

    pub fn save_session(&self, state: &BrowserState) -> Result<()> {
        if self.private {
            return Ok(());
        }
        let path = self.session_path();
        write_atomic(&path, &serde_json::to_vec_pretty(state)?)
    }

    pub fn export_user_data(&self, state: &BrowserState, destination: &Path) -> Result<()> {
        let export = ExportFile {
            format: "zen-rust-export-v1".into(),
            bookmarks: state.bookmarks.clone(),
            history: state.history.clone(),
            settings: state.settings.clone(),
        };
        write_atomic(destination, &serde_json::to_vec_pretty(&export)?)
    }

    /// Imports only a file explicitly chosen by the user. This never scans or reads another
    /// browser's profile directory by itself.
    pub fn import_user_data(&self, source: &Path, state: &mut BrowserState) -> Result<usize> {
        let bytes = fs::read(source).with_context(|| format!("reading {}", source.display()))?;
        if let Ok(export) = serde_json::from_slice::<ExportFile>(&bytes) {
            if export.format != "zen-rust-export-v1" {
                bail!("unsupported export format");
            }
            let mut added = 0;
            for bookmark in export.bookmarks {
                if !state.bookmarks.iter().any(|item| item.url == bookmark.url) {
                    state.bookmarks.push(bookmark);
                    added += 1;
                }
            }
            state.history.extend(export.history);
            state.settings = export.settings;
            return Ok(added);
        }

        let text = String::from_utf8(bytes)
            .context("import file is neither Zen export JSON nor UTF-8 bookmarks HTML")?;
        let mut added = 0;
        for line in text.lines() {
            let Some(rest) = line.split_once("HREF=\"").map(|(_, rest)| rest) else {
                continue;
            };
            let Some((url, rest)) = rest.split_once('\"') else {
                continue;
            };
            let title = rest
                .split_once('>')
                .and_then(|(_, title)| title.split_once('<'))
                .map(|(title, _)| title.trim())
                .filter(|title| !title.is_empty())
                .unwrap_or(url);
            if (url.starts_with("http://") || url.starts_with("https://"))
                && !state.bookmarks.iter().any(|item| item.url == url)
            {
                state.bookmarks.push(zen_state::Bookmark {
                    url: url.into(),
                    title: title.into(),
                    folder: "Imported".into(),
                });
                added += 1;
            }
        }
        if added == 0 {
            bail!("no bookmarks found in the selected file");
        }
        Ok(added)
    }

    pub fn clear_profile_data(&self) -> Result<()> {
        for name in ["session.json", "export.json"] {
            let path = self.root.join(name);
            if path.is_dir() {
                fs::remove_dir_all(&path)
                    .with_context(|| format!("removing {}", path.display()))?;
            } else if path.exists() {
                fs::remove_file(&path).with_context(|| format!("removing {}", path.display()))?;
            }
        }
        Ok(())
    }

    pub fn destroy_private(self) {
        if self.private {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

impl Drop for Profile {
    fn drop(&mut self) {
        if self.private {
            let _ = fs::remove_dir_all(&self.root);
        }
    }
}

#[derive(serde::Serialize, serde::Deserialize)]
struct ExportFile {
    format: String,
    bookmarks: Vec<zen_state::Bookmark>,
    history: Vec<zen_state::HistoryEntry>,
    settings: zen_state::BrowserSettings,
}

fn sanitize_name(name: &str) -> String {
    let clean: String = name
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                ch
            } else {
                '-'
            }
        })
        .collect();
    if clean.is_empty() {
        "default".into()
    } else {
        clean
    }
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).with_context(|| format!("creating {}", parent.display()))?;
    }
    let temporary = path.with_extension("tmp");
    fs::write(&temporary, bytes).with_context(|| format!("writing {}", temporary.display()))?;
    fs::rename(&temporary, path).with_context(|| format!("replacing {}", path.display()))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names_are_sanitized() {
        assert_eq!(sanitize_name("work/personal"), "work-personal");
        assert_eq!(sanitize_name(""), "default");
    }

    #[test]
    fn load_session_normalizes_migrated_state() {
        let root = std::env::temp_dir().join(format!(
            "zen-profile-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let profile = Profile {
            name: "test".into(),
            root: root.clone(),
            private: false,
        };
        let mut state = BrowserState::default();
        state.active_tab = Some(zen_state::TabId::new());
        state.active_workspace = zen_state::WorkspaceId::new();
        fs::write(profile.session_path(), serde_json::to_vec(&state).unwrap()).unwrap();
        let loaded = profile.load_session().unwrap().unwrap();
        assert!(
            loaded
                .workspaces
                .iter()
                .any(|workspace| workspace.id == loaded.active_workspace)
        );
        assert_eq!(loaded.active_tab, None);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn private_profile_is_ephemeral() {
        let root = {
            let profile = Profile::private().unwrap();
            assert!(profile.root.exists());
            profile.root.clone()
        };
        assert!(!root.exists());
    }
}
