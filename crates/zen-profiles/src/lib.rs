//! Persistent browser profiles and session storage.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
use zen_state::BrowserState;

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    pub root: PathBuf,
    pub private: bool,
}

#[derive(Debug)]
pub struct ProfileLock {
    path: PathBuf,
}

impl Drop for ProfileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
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

    pub fn open_owned(name: &str) -> Result<(Self, ProfileLock)> {
        Self::open_owned_in(name, &Self::default_root())
    }

    pub fn open_owned_in(name: &str, profiles_root: &Path) -> Result<(Self, ProfileLock)> {
        let safe = sanitize_name(name);
        let root = profiles_root.join(&safe);
        fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        let primary_lock = root.join("owner-primary.lock");
        if let Some(lock) = acquire_lock(&primary_lock)? {
            return Ok((
                Self {
                    name: safe,
                    root,
                    private: false,
                },
                lock,
            ));
        }

        let instances = root.join("instances");
        fs::create_dir_all(&instances)
            .with_context(|| format!("creating {}", instances.display()))?;
        for slot in 1..64 {
            let instance_root = instances.join(format!("window-{slot}"));
            fs::create_dir_all(&instance_root)
                .with_context(|| format!("creating {}", instance_root.display()))?;
            let lock_path = instance_root.join("owner.lock");
            if let Some(lock) = acquire_lock(&lock_path)? {
                return Ok((
                    Self {
                        name: format!("{safe}-window-{slot}"),
                        root: instance_root,
                        private: false,
                    },
                    lock,
                ));
            }
        }
        bail!("too many browser windows are using profile {safe}");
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

fn acquire_lock(path: &Path) -> Result<Option<ProfileLock>> {
    for _ in 0..2 {
        match OpenOptions::new().write(true).create_new(true).open(path) {
            Ok(mut file) => {
                writeln!(file, "{}", std::process::id())
                    .with_context(|| format!("writing {}", path.display()))?;
                file.sync_all()
                    .with_context(|| format!("syncing {}", path.display()))?;
                return Ok(Some(ProfileLock {
                    path: path.to_path_buf(),
                }));
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => {
                if lock_is_stale(path) {
                    let _ = fs::remove_file(path);
                    continue;
                }
                return Ok(None);
            }
            Err(error) => {
                return Err(error).with_context(|| format!("opening {}", path.display()));
            }
        }
    }
    Ok(None)
}

fn lock_is_stale(path: &Path) -> bool {
    let Ok(contents) = fs::read_to_string(path) else {
        return false;
    };
    let Ok(pid) = contents.trim().parse::<u32>() else {
        return false;
    };
    if pid == std::process::id() {
        return false;
    }
    #[cfg(target_os = "linux")]
    {
        !Path::new("/proc").join(pid.to_string()).exists()
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = pid;
        false
    }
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
    let name = path
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("session.json");
    let unique = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_nanos())
        .unwrap_or(0);
    static WRITE_SERIAL: AtomicU64 = AtomicU64::new(0);
    let temporary = path.with_file_name(format!(
        ".{name}.tmp-{}-{unique}-{}",
        std::process::id(),
        WRITE_SERIAL.fetch_add(1, Ordering::Relaxed)
    ));
    let result = (|| -> Result<()> {
        let mut file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .with_context(|| format!("creating {}", temporary.display()))?;
        file.write_all(bytes)
            .with_context(|| format!("writing {}", temporary.display()))?;
        file.sync_all()
            .with_context(|| format!("syncing {}", temporary.display()))?;
        drop(file);
        fs::rename(&temporary, path).with_context(|| format!("replacing {}", path.display()))?;
        #[cfg(unix)]
        if let Some(parent) = path.parent() {
            fs::File::open(parent)
                .and_then(|directory| directory.sync_all())
                .with_context(|| format!("syncing {}", parent.display()))?;
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_names_are_sanitized() {
        assert_eq!(sanitize_name("work/personal"), "work-personal");
        assert_eq!(sanitize_name(""), "default");
    }

    fn test_root(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!(
            "zen-{name}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ))
    }

    #[test]
    fn owned_profile_windows_use_independent_session_roots() {
        let root = test_root("owned-profile");
        let (first, first_lock) = Profile::open_owned_in("default", &root).unwrap();
        let (second, second_lock) = Profile::open_owned_in("default", &root).unwrap();
        assert_ne!(first.session_path(), second.session_path());
        assert!(second.root.ends_with("instances/window-1"));

        let mut first_state = BrowserState::default();
        first_state.new_tab("https://first.test", false);
        let mut second_state = BrowserState::default();
        second_state.new_tab("https://second.test", false);
        first.save_session(&first_state).unwrap();
        second.save_session(&second_state).unwrap();
        assert_eq!(
            first.load_session().unwrap().unwrap().tabs[0].url,
            "https://first.test"
        );
        assert_eq!(
            second.load_session().unwrap().unwrap().tabs[0].url,
            "https://second.test"
        );

        drop(first_lock);
        let (primary_again, _lock) = Profile::open_owned_in("default", &root).unwrap();
        assert_eq!(primary_again.session_path(), first.session_path());
        drop(second_lock);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn stale_owner_lock_is_reclaimed() {
        let root = test_root("stale-lock");
        let profile_root = root.join("default");
        fs::create_dir_all(&profile_root).unwrap();
        fs::write(profile_root.join("owner-primary.lock"), "99999999\n").unwrap();
        let (profile, _lock) = Profile::open_owned_in("default", &root).unwrap();
        assert_eq!(profile.root, profile_root);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn concurrent_atomic_session_writes_leave_valid_json() {
        let root = test_root("atomic-write");
        let profile = std::sync::Arc::new(Profile {
            name: "test".into(),
            root: root.clone(),
            private: false,
        });
        std::thread::scope(|scope| {
            for writer in 0..8 {
                let profile = profile.clone();
                scope.spawn(move || {
                    for iteration in 0..12 {
                        let mut state = BrowserState::default();
                        state.new_tab(format!("https://writer-{writer}-{iteration}.test"), false);
                        profile.save_session(&state).unwrap();
                    }
                });
            }
        });
        let bytes = fs::read(root.join("session.json")).unwrap();
        let state: BrowserState = serde_json::from_slice(&bytes).unwrap();
        assert!(!state.tabs.is_empty());
        assert_eq!(
            fs::read_dir(&root)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().contains(".tmp-"))
                .count(),
            0
        );
        let _ = fs::remove_dir_all(root);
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
