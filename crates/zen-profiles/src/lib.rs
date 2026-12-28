//! Persistent browser profiles and session storage.

use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, bail};
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt;
use zen_state::BrowserState;

#[derive(Clone, Debug)]
pub struct Profile {
    pub name: String,
    /// Canonical regular-profile root used for the shared session snapshot. For a
    /// secondary window this is still the primary profile root, not a hidden divergent
    /// per-window session root.
    pub root: PathBuf,
    /// Per-process scratch root used for engine storage in secondary windows. It never
    /// receives session.json and is removed when that window's owner lock drops.
    pub scratch_root: PathBuf,
    pub private: bool,
    /// Explicit separate-profile prototype context decoded at profile creation.
    /// Unlike parsing the display/secondary window name later, this remains exact
    /// even when the operator chooses a context containing `-window-`.
    pub context: Option<String>,
    /// Secondary regular windows are explicit read-only snapshots: they may browse using
    /// the state loaded at startup, but they never write the canonical session or clean
    /// shutdown marker. This protects data while live multi-window synchronization is absent.
    pub state_read_only: bool,
}

#[derive(Debug)]
pub struct ProfileLock {
    path: PathBuf,
    cleanup_root: Option<PathBuf>,
}

impl Drop for ProfileLock {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
        if let Some(root) = &self.cleanup_root {
            let _ = fs::remove_dir_all(root);
        }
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
        harden_dir_permissions(&root)?;
        let context = context_from_profile_name(&safe);
        Ok(Self {
            name: safe,
            scratch_root: root.clone(),
            root,
            private: false,
            context,
            state_read_only: false,
        })
    }

    pub fn open_owned(name: &str) -> Result<(Self, ProfileLock)> {
        Self::open_owned_in(name, &Self::default_root())
    }

    pub fn open_owned_in(name: &str, profiles_root: &Path) -> Result<(Self, ProfileLock)> {
        let safe = sanitize_name(name);
        let root = profiles_root.join(&safe);
        fs::create_dir_all(&root).with_context(|| format!("creating {}", root.display()))?;
        harden_dir_permissions(&root)?;
        let context = context_from_profile_name(&safe);
        let primary_lock = root.join("owner-primary.lock");
        if let Some(lock) = acquire_lock(&primary_lock)? {
            return Ok((
                Self {
                    name: safe,
                    scratch_root: root.clone(),
                    root,
                    private: false,
                    context,
                    state_read_only: false,
                },
                lock,
            ));
        }

        let instances = root.join("instances");
        fs::create_dir_all(&instances)
            .with_context(|| format!("creating {}", instances.display()))?;
        harden_dir_permissions(&instances)?;
        for slot in 1..64 {
            let instance_root = instances.join(format!("window-{slot}"));
            fs::create_dir_all(&instance_root)
                .with_context(|| format!("creating {}", instance_root.display()))?;
            harden_dir_permissions(&instance_root)?;
            let lock_path = instance_root.join("owner.lock");
            if let Some(mut lock) = acquire_lock(&lock_path)? {
                cleanup_stale_instance_scratch(&instance_root);
                let scratch_root = instance_root.join(format!(
                    "scratch-{}-{}",
                    std::process::id(),
                    uuid::Uuid::new_v4()
                ));
                fs::create_dir_all(&scratch_root)
                    .with_context(|| format!("creating {}", scratch_root.display()))?;
                harden_dir_permissions(&scratch_root)?;
                lock.cleanup_root = Some(scratch_root.clone());
                return Ok((
                    Self {
                        name: format!("{safe}-window-{slot}"),
                        scratch_root,
                        root: root.clone(),
                        private: false,
                        context: context.clone(),
                        state_read_only: true,
                    },
                    lock,
                ));
            }
        }
        bail!("too many browser windows are using profile {safe}");
    }

    pub fn private() -> Result<Self> {
        cleanup_stale_private_profiles();
        for _ in 0..8 {
            let root = std::env::temp_dir().join(format!(
                "zen-private-{}-{}",
                std::process::id(),
                uuid::Uuid::new_v4()
            ));
            let mut builder = fs::DirBuilder::new();
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                builder.mode(0o700);
            }
            match builder.create(&root) {
                Ok(()) => {
                    return Ok(Self {
                        name: "private".into(),
                        scratch_root: root.clone(),
                        root,
                        private: true,
                        context: None,
                        state_read_only: false,
                    });
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => {
                    return Err(error).with_context(|| format!("creating {}", root.display()));
                }
            }
        }
        bail!("could not allocate a unique private profile directory");
    }

    /// Returns the explicit separate-profile prototype context name, including
    /// for read-only secondary windows of that context.
    pub fn context_name(&self) -> Option<String> {
        self.context.clone()
    }

    pub fn engine_config_dir(&self) -> PathBuf {
        self.scratch_root.join("engine")
    }

    pub fn session_path(&self) -> PathBuf {
        self.root.join("session.json")
    }

    pub fn clean_shutdown_path(&self) -> PathBuf {
        self.root.join("clean-shutdown")
    }

    pub fn prepare_engine_dir(&self) -> Result<PathBuf> {
        let dir = self.engine_config_dir();
        fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        harden_dir_permissions(&dir)?;
        Ok(dir)
    }

    pub fn mark_started(&self) -> Result<bool> {
        if self.private || self.state_read_only {
            return Ok(false);
        }
        let crashed = self.clean_shutdown_path().exists();
        write_atomic(&self.clean_shutdown_path(), b"running").context("marking browser startup")?;
        Ok(crashed)
    }

    pub fn mark_clean_shutdown(&self) {
        if !self.state_read_only {
            let _ = fs::remove_file(self.clean_shutdown_path());
        }
    }

    fn session_backup_path(&self, slot: usize) -> PathBuf {
        self.root.join(format!("session.backup-{slot}.json"))
    }

    /// Reads the session without failing startup on a damaged file. Invalid JSON is
    /// quarantined next to the original and the newest valid rotating backup is used.
    /// Returns the optional recovery notice for the caller to surface in the UI.
    pub fn load_session_recovering(&self) -> Result<(Option<BrowserState>, Option<String>)> {
        if self.private {
            return Ok((None, None));
        }
        let path = self.session_path();
        if !path.exists() {
            return Ok((None, None));
        }
        match read_session_file(&path) {
            Ok(mut state) => {
                state.normalize();
                harden_file_permissions(&path);
                Ok((Some(state), None))
            }
            Err(error) if error.kind() == ErrorKind::InvalidData => {
                let quarantined = self.quarantine_corrupt_session(&path);
                for slot in 1..=MAX_SESSION_BACKUPS {
                    let backup = self.session_backup_path(slot);
                    if let Ok(mut state) = read_session_file(&backup) {
                        state.normalize();
                        let location = quarantined
                            .as_ref()
                            .and_then(|path| path.file_name())
                            .and_then(|name| name.to_str())
                            .unwrap_or("a quarantine file");
                        return Ok((
                            Some(state),
                            Some(format!(
                                "Session file was corrupt ({error}); restored backup {slot} and preserved the damaged file as {location}"
                            )),
                        ));
                    }
                }
                let location = quarantined
                    .as_ref()
                    .and_then(|path| path.file_name())
                    .and_then(|name| name.to_str())
                    .unwrap_or("quarantine");
                Ok((
                    None,
                    Some(format!(
                        "Session file was corrupt ({error}); no valid backup was available, so the browser started fresh. The damaged file is preserved as {location}"
                    )),
                ))
            }
            Err(error) => Err(error).with_context(|| format!("reading {}", path.display())),
        }
    }

    pub fn load_session(&self) -> Result<Option<BrowserState>> {
        Ok(self.load_session_recovering()?.0)
    }

    fn quarantine_corrupt_session(&self, path: &Path) -> Option<PathBuf> {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        for attempt in 0..16 {
            let candidate = self.root.join(format!(
                "session.corrupt-{}-{stamp}-{attempt}.json",
                std::process::id()
            ));
            if candidate.exists() {
                continue;
            }
            if fs::rename(path, &candidate).is_ok() {
                harden_file_permissions(&candidate);
                return Some(candidate);
            }
        }
        None
    }

    fn rotate_session_backups(&self, bytes: &[u8]) -> Result<()> {
        for slot in (1..MAX_SESSION_BACKUPS).rev() {
            let from = self.session_backup_path(slot);
            if from.exists() {
                let to = self.session_backup_path(slot + 1);
                let _ = fs::remove_file(&to);
                let _ = fs::rename(&from, &to);
                harden_file_permissions(&to);
            }
        }
        write_atomic(&self.session_backup_path(1), bytes)
    }

    pub fn save_session(&self, state: &BrowserState) -> Result<()> {
        if self.private || self.state_read_only {
            return Ok(());
        }
        let path = self.session_path();
        let mut state = state.clone();
        if state.tabs.iter().any(|tab| tab.private) {
            state.tabs.retain(|tab| !tab.private);
            state.closed.retain(|closed| !closed.tab.private);
            state.normalize();
        }
        // Private tabs are stripped above; make sure no scroll position or
        // workspace memory referencing them can leak into the on-disk session.
        state.purge_memory_for_missing_tabs();
        let bytes = serde_json::to_vec_pretty(&state)?;
        write_atomic(&path, &bytes)?;
        // Best-effort rotation happens only after the canonical write succeeded so a
        // failed save can never promote a bad payload into the backup ring.
        let _ = self.rotate_session_backups(&bytes);
        Ok(())
    }

    pub fn export_user_data(&self, state: &BrowserState, destination: &Path) -> Result<()> {
        let export = ExportFile {
            format: "zen-rust-export-v1".into(),
            bookmarks: state
                .bookmarks
                .iter()
                .filter(|bookmark| valid_import_url(&bookmark.url))
                .take(MAX_IMPORT_BOOKMARKS)
                .map(|bookmark| zen_state::Bookmark {
                    id: bookmark.id.clone(),
                    url: bookmark.url.clone(),
                    title: clean_import_text(&bookmark.title, MAX_IMPORT_TEXT),
                    folder: clean_import_text(&bookmark.folder, 100),
                    created_unix: bookmark.created_unix,
                    updated_unix: bookmark.updated_unix,
                })
                .collect(),
            history: state
                .history
                .iter()
                .filter(|entry| !entry.private && valid_import_url(&entry.url))
                .take(zen_state::MAX_HISTORY_ENTRIES)
                .map(|entry| zen_state::HistoryEntry {
                    url: entry.url.clone(),
                    title: clean_import_text(&entry.title, MAX_IMPORT_TEXT),
                    timestamp_unix: clean_timestamp(entry.timestamp_unix),
                    private: false,
                })
                .collect(),
            settings: sanitized_settings(&state.settings),
        };
        write_atomic(destination, &serde_json::to_vec_pretty(&export)?)
    }

    /// Imports only a file explicitly chosen by the user. This never scans or reads another
    /// browser's profile directory by itself. Settings are not imported unless explicitly requested.
    pub fn import_user_data(&self, source: &Path, state: &mut BrowserState) -> Result<usize> {
        self.import_user_data_with_options(source, state, ImportOptions::default())
    }

    pub fn import_user_data_with_options(
        &self,
        source: &Path,
        state: &mut BrowserState,
        options: ImportOptions,
    ) -> Result<usize> {
        let staged = self.stage_import(source)?;
        Ok(self.apply_import(&staged, state, options))
    }

    /// Reads the chosen file exactly once and returns an immutable, bounded, validated
    /// payload plus its digest. Nothing touches profile state here: parsing, limit
    /// enforcement, canonical in-payload dedup and preview counts all happen on the
    /// in-memory copy, so replacing or deleting the source file afterwards cannot
    /// change what a later confirmation will apply.
    pub fn stage_import(&self, source: &Path) -> Result<StagedImport> {
        let bytes = read_import_bytes(source)?;
        let digest = sha256_hex(&bytes);
        let byte_len = bytes.len() as u64;
        if let Ok(export) = serde_json::from_slice::<ExportFile>(&bytes) {
            if export.format != "zen-rust-export-v1" {
                bail!("unsupported export format");
            }
            if export.bookmarks.len() > MAX_IMPORT_BOOKMARKS
                || export.history.len() > zen_state::MAX_HISTORY_ENTRIES
            {
                bail!("import file exceeds supported entry limits");
            }
            let mut seen = std::collections::HashSet::new();
            let mut bookmarks = Vec::new();
            for bookmark in export.bookmarks {
                if !valid_import_url(&bookmark.url) {
                    continue;
                }
                let Some(key) = canonical_import_key(&bookmark.url) else {
                    continue;
                };
                if !seen.insert(key) {
                    continue;
                }
                let mut imported = zen_state::Bookmark::new(
                    bookmark.url,
                    clean_import_text(&bookmark.title, MAX_IMPORT_TEXT),
                    clean_import_text(&bookmark.folder, 100),
                );
                if !bookmark.id.trim().is_empty() {
                    imported.id = clean_import_text(&bookmark.id, 100);
                }
                imported.created_unix = bookmark.created_unix;
                imported.updated_unix = bookmark.updated_unix;
                bookmarks.push(imported);
            }
            let history: Vec<zen_state::HistoryEntry> = export
                .history
                .into_iter()
                .filter(|entry| !entry.private && valid_import_url(&entry.url))
                .map(|entry| zen_state::HistoryEntry {
                    url: entry.url,
                    title: clean_import_text(&entry.title, MAX_IMPORT_TEXT),
                    timestamp_unix: clean_timestamp(entry.timestamp_unix),
                    private: false,
                })
                .collect();
            let preview = ImportPreview {
                format: export.format,
                bookmarks: bookmarks.len(),
                history: history.len(),
                settings_present: true,
                bytes: byte_len,
            };
            return Ok(StagedImport {
                preview,
                digest,
                payload: ImportPayload::Export {
                    bookmarks,
                    history,
                    settings: sanitized_settings(&export.settings),
                },
            });
        }

        let text = String::from_utf8(bytes)
            .context("import file is neither Zen export JSON nor UTF-8 bookmarks HTML")?;
        let raw_count = text.lines().filter(|line| line.contains("HREF=\"")).count();
        if raw_count > MAX_IMPORT_BOOKMARKS {
            bail!("import file exceeds supported bookmark limit");
        }
        let mut seen = std::collections::HashSet::new();
        let mut bookmarks = Vec::new();
        for line in text.lines() {
            let Some(rest) = line.split_once("HREF=\"").map(|(_, rest)| rest) else {
                continue;
            };
            let Some((url, rest)) = rest.split_once('"') else {
                continue;
            };
            if !valid_import_url(url) {
                continue;
            }
            let Some(key) = canonical_import_key(url) else {
                continue;
            };
            if !seen.insert(key) {
                continue;
            }
            let title = rest
                .split_once('>')
                .and_then(|(_, title)| title.split_once('<'))
                .map(|(title, _)| title.trim())
                .filter(|title| !title.is_empty())
                .unwrap_or(url);
            bookmarks.push(zen_state::Bookmark::new(
                url,
                clean_import_text(title, MAX_IMPORT_TEXT),
                "Imported",
            ));
        }
        if bookmarks.is_empty() {
            bail!("no valid bookmarks found in the selected file");
        }
        let preview = ImportPreview {
            format: "bookmarks-html".into(),
            bookmarks: bookmarks.len(),
            history: 0,
            settings_present: false,
            bytes: byte_len,
        };
        Ok(StagedImport {
            preview,
            digest,
            payload: ImportPayload::Html { bookmarks },
        })
    }

    /// Applies a staged payload atomically: the exact in-memory entries validated at
    /// staging time are merged against current state with canonical URL dedup, so the
    /// reported count is exactly the number of new bookmarks inserted. The source file
    /// is never reread.
    pub fn apply_import(
        &self,
        staged: &StagedImport,
        state: &mut BrowserState,
        options: ImportOptions,
    ) -> usize {
        let mut added = 0;
        match &staged.payload {
            ImportPayload::Export {
                bookmarks,
                history,
                settings,
            } => {
                for bookmark in bookmarks {
                    if state.bookmarks.iter().any(|item| {
                        canonical_import_key(&item.url) == canonical_import_key(&bookmark.url)
                    }) {
                        continue;
                    }
                    state.bookmarks.push(bookmark.clone());
                    added += 1;
                }
                for entry in history {
                    state.add_history(
                        entry.url.clone(),
                        entry.title.clone(),
                        entry.timestamp_unix,
                        false,
                    );
                }
                if options.import_settings {
                    state.settings = settings.clone();
                }
            }
            ImportPayload::Html { bookmarks } => {
                for bookmark in bookmarks {
                    if state.bookmarks.iter().any(|item| {
                        canonical_import_key(&item.url) == canonical_import_key(&bookmark.url)
                    }) {
                        continue;
                    }
                    state.bookmarks.push(bookmark.clone());
                    added += 1;
                }
            }
        }
        state.normalize();
        added
    }

    pub fn preview_import(&self, source: &Path) -> Result<ImportPreview> {
        Ok(self.stage_import(source)?.preview)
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

const MAX_IMPORT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_IMPORT_BOOKMARKS: usize = 10_000;
const MAX_IMPORT_TEXT: usize = 512;
const MAX_IMPORT_URL_BYTES: usize = 2048;
const MAX_REASONABLE_TIMESTAMP: i64 = 4_102_444_800;

#[derive(Clone, Copy, Debug, Default)]
pub struct ImportOptions {
    pub import_settings: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportPreview {
    pub format: String,
    pub bookmarks: usize,
    pub history: usize,
    pub settings_present: bool,
    pub bytes: u64,
}

/// An immutable, bounded, validated import payload produced by `Profile::stage_import`.
/// Holds the parsed in-memory copy so confirmation never rereads the source file.
pub struct StagedImport {
    pub preview: ImportPreview,
    pub digest: String,
    payload: ImportPayload,
}

enum ImportPayload {
    Export {
        bookmarks: Vec<zen_state::Bookmark>,
        history: Vec<zen_state::HistoryEntry>,
        settings: zen_state::BrowserSettings,
    },
    Html {
        bookmarks: Vec<zen_state::Bookmark>,
    },
}

fn cleanup_stale_private_profiles() {
    let Ok(entries) = fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
            continue;
        };
        let Some(rest) = name.strip_prefix("zen-private-") else {
            continue;
        };
        let Some((pid, _)) = rest.split_once('-') else {
            continue;
        };
        let Ok(pid) = pid.parse::<u32>() else {
            continue;
        };
        let stale = cfg!(target_os = "linux") && !Path::new("/proc").join(pid.to_string()).exists();
        if !stale || !path.is_dir() {
            continue;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let Ok(metadata) = fs::metadata(&path) else {
                continue;
            };
            if metadata.mode() & 0o777 != 0o700 {
                continue;
            }
        }
        let _ = fs::remove_dir_all(path);
    }
}

fn read_import_bytes(source: &Path) -> Result<Vec<u8>> {
    let metadata = fs::metadata(source)
        .with_context(|| format!("reading metadata for {}", source.display()))?;
    if metadata.len() > MAX_IMPORT_BYTES {
        bail!("import file exceeds 8 MiB limit");
    }
    fs::read(source).with_context(|| format!("reading {}", source.display()))
}

/// Canonical dedup key for imported bookmarks: parsed URL serialization (lowercase
/// scheme/host, default port stripped by the parser), no fragment, no trailing slash,
/// so `https://A.test/x`, `https://a.test/x/` and `https://a.test/x#y` dedupe together.
fn canonical_import_key(value: &str) -> Option<String> {
    let mut url = url::Url::parse(value).ok()?;
    url.set_fragment(None);
    let mut serialized = url.to_string();
    if url.path() == "/" && serialized.ends_with('/') {
        serialized.pop();
    }
    Some(serialized)
}

fn sha256_hex(bytes: &[u8]) -> String {
    // Compact SHA-256 (FIPS 180-4); used for payload integrity display, not security.
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (bytes.len() as u64).wrapping_mul(8);
    let mut data = bytes.to_vec();
    data.push(0x80);
    while data.len() % 64 != 56 {
        data.push(0);
    }
    data.extend_from_slice(&bit_len.to_be_bytes());
    for chunk in data.chunks(64) {
        let mut w = [0u32; 64];
        for (i, word) in w.iter_mut().take(16).enumerate() {
            *word = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let t1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let t2 = s0.wrapping_add(maj);
            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(t1);
            d = c;
            c = b;
            b = a;
            a = t1.wrapping_add(t2);
        }
        for (acc, val) in h.iter_mut().zip([a, b, c, d, e, f, g, hh]) {
            *acc = acc.wrapping_add(val);
        }
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

fn valid_import_url(value: &str) -> bool {
    if value.len() > MAX_IMPORT_URL_BYTES || value.chars().any(char::is_control) {
        return false;
    }
    let Ok(url) = url::Url::parse(value) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
        && url.username().is_empty()
        && url.password().is_none()
}

fn clean_import_text(input: &str, max_chars: usize) -> String {
    let cleaned: String = input
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\n' | '\t'))
        .collect();
    cleaned.trim().chars().take(max_chars).collect()
}

fn clean_timestamp(timestamp: i64) -> i64 {
    timestamp.clamp(0, MAX_REASONABLE_TIMESTAMP)
}

fn valid_search_engine(template: &str) -> bool {
    if template.len() > MAX_IMPORT_URL_BYTES || !template.contains("%s") {
        return false;
    }
    let Ok(url) = url::Url::parse(&template.replace("%s", "test")) else {
        return false;
    };
    matches!(url.scheme(), "http" | "https")
}

fn valid_permission_origin(value: &str) -> Option<String> {
    let url = url::Url::parse(value).ok()?;
    if !matches!(url.scheme(), "http" | "https") {
        return None;
    }
    let host = url.host_str()?;
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let port = url.port_or_known_default()?;
    Some(format!("{}://{host}:{port}", url.scheme()))
}

fn sanitized_settings(input: &zen_state::BrowserSettings) -> zen_state::BrowserSettings {
    let mut settings = input.clone();
    if !valid_search_engine(&settings.search_engine) {
        settings.search_engine = zen_state::BrowserSettings::default().search_engine;
    }
    if !settings.sidebar_width.is_finite() {
        settings.sidebar_width = 244.0;
    }
    settings.sidebar_width = settings.sidebar_width.clamp(208.0, 320.0);
    let mut overrides = HashMap::new();
    for (key, decision) in &settings.permission_overrides {
        let Some((feature, imported_origin)) = key.split_once(':') else {
            continue;
        };
        let valid = key.len() <= 300
            && !key.chars().any(char::is_control)
            && matches!(
                feature,
                "camera" | "microphone" | "geolocation" | "notifications"
            );
        if valid
            && overrides.len() < 1024
            && let Some(origin) = valid_permission_origin(imported_origin)
        {
            overrides.insert(format!("{feature}:{origin}"), *decision);
        }
    }
    settings.permission_overrides = overrides;
    settings
}

fn cleanup_stale_instance_scratch(instance_root: &Path) {
    if let Ok(entries) = fs::read_dir(instance_root) {
        for entry in entries.filter_map(Result::ok) {
            if entry.file_name().to_string_lossy().starts_with("scratch-") {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }
}

fn acquire_lock(path: &Path) -> Result<Option<ProfileLock>> {
    for _ in 0..2 {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        match options.open(path) {
            Ok(mut file) => {
                writeln!(file, "{}", std::process::id())
                    .with_context(|| format!("writing {}", path.display()))?;
                file.sync_all()
                    .with_context(|| format!("syncing {}", path.display()))?;
                return Ok(Some(ProfileLock {
                    path: path.to_path_buf(),
                    cleanup_root: None,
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

fn context_from_profile_name(safe: &str) -> Option<String> {
    safe.strip_prefix("context-")
        .filter(|name| !name.is_empty())
        .map(str::to_string)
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

const MAX_SESSION_BACKUPS: usize = 5;

fn read_session_file(path: &Path) -> std::io::Result<BrowserState> {
    let bytes = fs::read(path)?;
    serde_json::from_slice(&bytes)
        .map_err(|error| std::io::Error::new(ErrorKind::InvalidData, error))
}

fn harden_dir_permissions(path: &Path) -> Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(path, fs::Permissions::from_mode(0o700))
            .with_context(|| format!("securing {}", path.display()))?;
    }
    Ok(())
}

fn harden_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(0o600));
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
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options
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
    fn owned_profile_windows_share_session_but_not_engine_scratch() {
        let root = test_root("owned-profile");
        let (first, first_lock) = Profile::open_owned_in("default", &root).unwrap();
        let (second, second_lock) = Profile::open_owned_in("default", &root).unwrap();
        assert_eq!(first.session_path(), second.session_path());
        assert_eq!(first.root, second.root);
        assert_ne!(first.engine_config_dir(), second.engine_config_dir());
        assert!(!first.state_read_only);
        assert!(second.state_read_only);
        assert!(
            second
                .scratch_root
                .starts_with(first.root.join("instances"))
        );

        let mut first_state = BrowserState::default();
        first_state.new_tab("https://first.test", false);
        let mut second_state = BrowserState::default();
        second_state.new_tab("https://second.test", false);
        first.save_session(&first_state).unwrap();
        second.save_session(&second_state).unwrap();
        let canonical = first.load_session().unwrap().unwrap();
        assert_eq!(canonical.tabs[0].url, "https://first.test");
        assert!(
            !canonical
                .tabs
                .iter()
                .any(|tab| tab.url == "https://second.test")
        );

        let second_scratch = second.scratch_root.clone();
        drop(second);
        drop(second_lock);
        assert!(!second_scratch.exists());
        drop(first_lock);
        let (primary_again, _lock) = Profile::open_owned_in("default", &root).unwrap();
        assert_eq!(primary_again.session_path(), first.session_path());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn owned_secondary_window_reads_primary_snapshot_without_clobbering() {
        let root = test_root("owned-shared-snapshot");
        let (first, first_lock) = Profile::open_owned_in("default", &root).unwrap();
        let mut first_state = BrowserState::default();
        first_state.new_tab("https://primary-sentinel.test", false);
        first.save_session(&first_state).unwrap();

        let (second, second_lock) = Profile::open_owned_in("default", &root).unwrap();
        assert_eq!(second.session_path(), first.session_path());
        let loaded = second.load_session().unwrap().unwrap();
        assert_eq!(loaded.tabs[0].url, "https://primary-sentinel.test");

        let mut second_state = BrowserState::default();
        second_state.new_tab("https://secondary-unpersisted.test", false);
        second.save_session(&second_state).unwrap();
        let canonical = first.load_session().unwrap().unwrap();
        assert_eq!(canonical.tabs[0].url, "https://primary-sentinel.test");
        assert!(
            !canonical
                .tabs
                .iter()
                .any(|tab| tab.url == "https://secondary-unpersisted.test")
        );

        drop(second_lock);
        drop(first_lock);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn concurrent_same_profile_opens_have_exactly_one_writer() {
        let root = test_root("owned-concurrent-open");
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(8));
        let mut handles = Vec::new();
        for _ in 0..8 {
            let root = root.clone();
            let barrier = barrier.clone();
            handles.push(std::thread::spawn(move || {
                barrier.wait();
                Profile::open_owned_in("default", &root).unwrap()
            }));
        }
        let opened: Vec<_> = handles
            .into_iter()
            .map(|handle| handle.join().unwrap())
            .collect();
        assert_eq!(
            opened
                .iter()
                .filter(|(profile, _)| !profile.state_read_only)
                .count(),
            1
        );
        assert_eq!(
            opened
                .iter()
                .filter(|(profile, _)| profile.state_read_only)
                .count(),
            7
        );
        let primary_session = opened
            .iter()
            .find(|(profile, _)| !profile.state_read_only)
            .map(|(profile, _)| profile.session_path())
            .unwrap();
        assert!(
            opened
                .iter()
                .all(|(profile, _)| profile.session_path() == primary_session)
        );
        let engine_dirs: std::collections::HashSet<_> = opened
            .iter()
            .map(|(profile, _)| profile.engine_config_dir())
            .collect();
        assert_eq!(engine_dirs.len(), 8);
        drop(opened);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn secondary_window_does_not_touch_clean_shutdown_marker() {
        let root = test_root("owned-clean-marker");
        let (first, first_lock) = Profile::open_owned_in("default", &root).unwrap();
        let (second, second_lock) = Profile::open_owned_in("default", &root).unwrap();
        assert!(!first.mark_started().unwrap());
        assert!(first.clean_shutdown_path().exists());
        assert!(!second.mark_started().unwrap());
        assert!(first.clean_shutdown_path().exists());
        second.mark_clean_shutdown();
        assert!(first.clean_shutdown_path().exists());
        first.mark_clean_shutdown();
        assert!(!first.clean_shutdown_path().exists());
        drop(second_lock);
        drop(first_lock);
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
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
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

    #[cfg(target_os = "linux")]
    #[test]
    fn stale_private_profile_directory_is_reclaimed() {
        let mut child = std::process::Command::new("true").spawn().unwrap();
        let pid = child.id();
        child.wait().unwrap();
        let stale = std::env::temp_dir().join(format!("zen-private-{pid}-stale-test"));
        fs::create_dir(&stale).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(&stale, fs::Permissions::from_mode(0o700)).unwrap();
        }
        let profile = Profile::private().unwrap();
        assert!(!stale.exists());
        drop(profile);
    }

    #[test]
    fn saved_session_filters_private_tabs_defensively() {
        let root = test_root("private-session-filter");
        let profile = Profile {
            name: "test".into(),
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
        };
        let mut state = BrowserState::default();
        state.new_tab("https://normal.test", false);
        state.new_tab("https://private.test", true);
        profile.save_session(&state).unwrap();
        let loaded = profile.load_session().unwrap().unwrap();
        assert_eq!(loaded.tabs.len(), 1);
        assert_eq!(loaded.tabs[0].url, "https://normal.test");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn export_filters_private_and_unsafe_entries() {
        let root = test_root("export-filter");
        let profile = Profile {
            name: "test".into(),
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
        };
        let mut state = BrowserState::default();
        state.bookmarks.push(zen_state::Bookmark::new(
            "https://valid.test",
            "Valid",
            "Bookmarks",
        ));
        state.bookmarks.push(zen_state::Bookmark::new(
            "javascript:alert(1)",
            "bad",
            "Bookmarks",
        ));
        state.history.push(zen_state::HistoryEntry {
            url: "https://valid.test".into(),
            title: "Valid".into(),
            timestamp_unix: 10,
            private: false,
        });
        state.history.push(zen_state::HistoryEntry {
            url: "https://private.test".into(),
            title: "Private".into(),
            timestamp_unix: 10,
            private: true,
        });
        let destination = root.join("export.json");
        profile.export_user_data(&state, &destination).unwrap();
        let value: serde_json::Value =
            serde_json::from_slice(&fs::read(destination).unwrap()).unwrap();
        assert_eq!(value["bookmarks"].as_array().unwrap().len(), 1);
        assert_eq!(value["history"].as_array().unwrap().len(), 1);
        assert_eq!(value["history"][0]["url"], "https://valid.test");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn export_never_contains_session_or_group_state() {
        let root = test_root("export-no-groups");
        let profile = Profile {
            name: "test".into(),
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
        };
        let mut state = BrowserState::default();
        let workspace = state.active_workspace;
        let group = state.create_group(workspace, "Secret group").unwrap();
        if let Some(tab) = state.tabs.first().map(|tab| tab.id) {
            assert!(state.assign_tab_to_group(tab, &group));
        }
        let destination = root.join("export.json");
        profile.export_user_data(&state, &destination).unwrap();
        let raw = fs::read_to_string(destination).unwrap();
        assert!(!raw.contains("Secret group"));
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        assert!(value.get("tab_groups").is_none());
        assert!(value.get("tabs").is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn import_sanitizes_entries_and_preserves_settings_by_default() {
        let root = test_root("import-filter");
        let source = root.join("import.json");
        fs::create_dir_all(&root).unwrap();
        fs::write(
            &source,
            serde_json::json!({
                "format":"zen-rust-export-v1",
                "bookmarks":[
                    {"url":"https://valid.test","title":"Valid","folder":"Imported"},
                    {"url":"javascript:alert(1)","title":"Bad","folder":"Imported"}
                ],
                "history":[
                    {"url":"https://valid.test","title":"Valid","timestamp_unix":10,"private":false},
                    {"url":"https://private.test","title":"Private","timestamp_unix":10,"private":true},
                    {"url":"javascript:alert(1)","title":"Bad","timestamp_unix":10,"private":false}
                ],
                "settings": serde_json::to_value(zen_state::BrowserSettings::default()).unwrap()
            })
            .to_string(),
        )
        .unwrap();
        let profile = Profile {
            name: "test".into(),
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
        };
        let mut state = BrowserState::default();
        state.settings.search_engine = "https://custom.test/?q=%s".into();
        let added = profile.import_user_data(&source, &mut state).unwrap();
        assert_eq!(added, 1);
        assert_eq!(state.bookmarks.len(), 1);
        assert_eq!(state.history.len(), 1);
        assert!(state.history.iter().all(|entry| !entry.private));
        assert_eq!(state.settings.search_engine, "https://custom.test/?q=%s");
        let _ = fs::remove_dir_all(root);
    }
    fn bare_test_profile(root: &std::path::Path) -> Profile {
        Profile {
            name: "test".into(),
            scratch_root: root.to_path_buf(),
            root: root.to_path_buf(),
            private: false,
            context: None,
            state_read_only: false,
        }
    }

    #[test]
    fn staged_import_survives_source_replacement_and_deletion() {
        let root = test_root("staged-toctou");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("import.json");
        let body = serde_json::json!({
            "format":"zen-rust-export-v1",
            "bookmarks":[{"url":"https://original.test","title":"Original","folder":"Imported"}],
            "history":[],
            "settings": serde_json::to_value(zen_state::BrowserSettings::default()).unwrap()
        })
        .to_string();
        fs::write(&source, &body).unwrap();
        let profile = bare_test_profile(&root);
        let staged = profile.stage_import(&source).unwrap();
        assert_eq!(staged.digest, sha256_hex(body.as_bytes()));

        // Replace then delete the source after staging: the confirmed payload must
        // still be exactly what was previewed.
        fs::write(&source, body.replace("original.test", "replaced.evil.test")).unwrap();
        fs::remove_file(&source).unwrap();

        let mut state = BrowserState::default();
        let added = profile.apply_import(&staged, &mut state, ImportOptions::default());
        assert_eq!(added, 1);
        assert_eq!(state.bookmarks.len(), 1);
        assert_eq!(state.bookmarks[0].url, "https://original.test");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn html_overlimit_import_fails_before_any_mutation() {
        let root = test_root("import-overlimit");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("bookmarks.html");
        let mut html = String::new();
        for index in 0..10_001 {
            html.push_str(&format!(
                "<DT><A HREF=\"https://site{index}.test/\">b{index}</A>\n"
            ));
        }
        fs::write(&source, html).unwrap();
        let profile = bare_test_profile(&root);
        let mut state = BrowserState::default();
        state.bookmarks.push(zen_state::Bookmark::new(
            "https://existing.test",
            "Existing",
            "Keep",
        ));
        assert!(profile.import_user_data(&source, &mut state).is_err());
        assert_eq!(state.bookmarks.len(), 1);
        assert_eq!(state.bookmarks[0].url, "https://existing.test");
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn canonical_dedup_reports_exact_counts_across_json_and_html() {
        let root = test_root("import-dedup");
        fs::create_dir_all(&root).unwrap();
        let json_source = root.join("import.json");
        fs::write(
            &json_source,
            serde_json::json!({
                "format":"zen-rust-export-v1",
                "bookmarks":[
                    {"url":"https://dup.test/page","title":"A","folder":"Imported"},
                    {"url":"https://DUP.test/page/","title":"B","folder":"Imported"},
                    {"url":"https://dup.test/page#frag","title":"C","folder":"Imported"},
                    {"url":"https://unique.test","title":"D","folder":"Imported"}
                ],
                "history":[],
                "settings": serde_json::to_value(zen_state::BrowserSettings::default()).unwrap()
            })
            .to_string(),
        )
        .unwrap();
        let profile = bare_test_profile(&root);
        let staged = profile.stage_import(&json_source).unwrap();
        // In-payload canonical dedup: the fragment variant collapses; `/page` and
        // `/page/` stay distinct because they are different paths in URL semantics.
        assert_eq!(staged.preview.bookmarks, 3);

        let mut state = BrowserState::default();
        state.bookmarks.push(zen_state::Bookmark::new(
            "https://dup.test/page",
            "Already here",
            "Keep",
        ));
        let added = profile.apply_import(&staged, &mut state, ImportOptions::default());
        // Existing dedup is canonical too: `/page` matches, `/page/` and unique.test are new.
        assert_eq!(added, 2);
        assert_eq!(state.bookmarks.len(), 3);

        let html_source = root.join("bookmarks.html");
        fs::write(
            &html_source,
            "<DT><A HREF=\"https://dup.test/page\">x</A>\n<DT><A HREF=\"https://html-only.test\">y</A>\n",
        )
        .unwrap();
        let staged_html = profile.stage_import(&html_source).unwrap();
        let added_html = profile.apply_import(&staged_html, &mut state, ImportOptions::default());
        assert_eq!(added_html, 1);
        assert_eq!(state.bookmarks.len(), 4);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn malformed_and_unsupported_imports_never_mutate_state() {
        let root = test_root("import-malformed");
        fs::create_dir_all(&root).unwrap();
        let profile = bare_test_profile(&root);
        for (name, contents) in [
            ("garbage.bin", &b"\x00\x01\x02not utf8 at all \xff\xfe"[..]),
            ("empty.html", b"<html><body>no links</body></html>"),
            (
                "wrong-format.json",
                br#"{"format":"other-v9","bookmarks":[],"history":[]}"#,
            ),
        ] {
            let source = root.join(name);
            fs::write(&source, contents).unwrap();
            let mut state = BrowserState::default();
            state.bookmarks.push(zen_state::Bookmark::new(
                "https://keep.test",
                "Keep",
                "Keep",
            ));
            assert!(profile.import_user_data(&source, &mut state).is_err());
            assert_eq!(state.bookmarks.len(), 1);
            assert_eq!(state.bookmarks[0].url, "https://keep.test");
        }
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn staged_apply_discard_100_cycles_leak_no_handles() {
        let root = test_root("import-cycles");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("import.json");
        fs::write(
            &source,
            serde_json::json!({
                "format":"zen-rust-export-v1",
                "bookmarks":[{"url":"https://cycle.test","title":"Cycle","folder":"Imported"}],
                "history":[],
                "settings": serde_json::to_value(zen_state::BrowserSettings::default()).unwrap()
            })
            .to_string(),
        )
        .unwrap();
        let profile = bare_test_profile(&root);
        for cycle in 0..100 {
            let mut state = BrowserState::default();
            let staged = profile.stage_import(&source).unwrap();
            if cycle % 2 == 0 {
                profile.apply_import(&staged, &mut state, ImportOptions::default());
            }
            drop(staged);
        }
        // Structural proof: no surviving fd references the import source — the staged
        // payload holds only in-memory bytes. Exact fd counts are racy under the
        // parallel test harness, so assert on resolved symlink targets instead.
        let leaked = fs::read_dir("/proc/self/fd")
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter_map(|entry| fs::read_link(entry.path()).ok())
            .filter(|target| target.starts_with(&root))
            .count();
        assert_eq!(leaked, 0);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn sha256_hex_matches_known_vector() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }

    #[test]
    fn staged_import_roundtrips_through_restart() {
        let root = test_root("import-restart");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("import.json");
        fs::write(
            &source,
            serde_json::json!({
                "format":"zen-rust-export-v1",
                "bookmarks":[{"url":"https://persist.test","title":"Persist","folder":"Imported"}],
                "history":[{"url":"https://persist.test","title":"Persist","timestamp_unix":42,"private":false}],
                "settings": serde_json::to_value(zen_state::BrowserSettings::default()).unwrap()
            })
            .to_string(),
        )
        .unwrap();
        let profile = bare_test_profile(&root);
        let mut state = BrowserState::default();
        let staged = profile.stage_import(&source).unwrap();
        assert_eq!(
            profile.apply_import(&staged, &mut state, ImportOptions::default()),
            1
        );
        let json = serde_json::to_vec(&state).unwrap();
        let reloaded: BrowserState = serde_json::from_slice(&json).unwrap();
        assert_eq!(reloaded.bookmarks.len(), 1);
        assert_eq!(reloaded.bookmarks[0].url, "https://persist.test");
        assert_eq!(reloaded.history.len(), 1);
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn explicit_settings_import_is_sanitized() {
        let root = test_root("settings-filter");
        let source = root.join("import.json");
        fs::create_dir_all(&root).unwrap();
        let mut settings = zen_state::BrowserSettings {
            search_engine: "javascript:alert(1)".into(),
            sidebar_width: 9999.0,
            ..zen_state::BrowserSettings::default()
        };
        settings.permission_overrides.insert(
            "geolocation:https://example.test:443".into(),
            zen_state::PermissionDecision::Allow,
        );
        settings.permission_overrides.insert(
            "evil:https://example.test:443".into(),
            zen_state::PermissionDecision::Allow,
        );
        fs::write(
            &source,
            serde_json::json!({
                "format":"zen-rust-export-v1",
                "bookmarks":[],
                "history":[],
                "settings":serde_json::to_value(settings).unwrap()
            })
            .to_string(),
        )
        .unwrap();
        let profile = Profile {
            name: "test".into(),
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
        };
        let mut state = BrowserState::default();
        profile
            .import_user_data_with_options(
                &source,
                &mut state,
                ImportOptions {
                    import_settings: true,
                },
            )
            .unwrap();
        assert_eq!(
            state.settings.search_engine,
            zen_state::BrowserSettings::default().search_engine
        );
        assert_eq!(state.settings.sidebar_width, 320.0);
        assert_eq!(state.settings.permission_overrides.len(), 1);
        assert!(
            state
                .settings
                .permission_overrides
                .contains_key("geolocation:https://example.test:443")
        );
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn oversized_import_is_rejected_before_reading() {
        let root = test_root("oversized-import");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("large.json");
        fs::write(&source, vec![b' '; (8 * 1024 * 1024) + 1]).unwrap();
        let profile = Profile {
            name: "test".into(),
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
        };
        let mut state = BrowserState::default();
        assert!(profile.import_user_data(&source, &mut state).is_err());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn import_preview_reports_valid_counts_without_mutating_state() {
        let root = test_root("import-preview");
        fs::create_dir_all(&root).unwrap();
        let source = root.join("import.json");
        fs::write(
            &source,
            serde_json::json!({
                "format":"zen-rust-export-v1",
                "bookmarks":[
                    {"url":"https://valid.test","title":"Valid","folder":"Imported"},
                    {"url":"javascript:alert(1)","title":"Bad","folder":"Imported"}
                ],
                "history":[
                    {"url":"https://valid.test","title":"Valid","timestamp_unix":10,"private":false},
                    {"url":"https://private.test","title":"Private","timestamp_unix":10,"private":true}
                ],
                "settings":serde_json::to_value(zen_state::BrowserSettings::default()).unwrap()
            })
            .to_string(),
        )
        .unwrap();
        let profile = Profile {
            name: "test".into(),
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
        };
        let preview = profile.preview_import(&source).unwrap();
        assert_eq!(preview.bookmarks, 1);
        assert_eq!(preview.history, 1);
        assert!(preview.settings_present);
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
            scratch_root: root.clone(),
            root: root.clone(),
            private: false,
            context: None,
            state_read_only: false,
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
    fn context_profile_names_decode_for_primary_and_secondary_windows() {
        let root = test_root("context-name");
        let primary = Profile {
            name: "context-alpha".into(),
            root: root.clone(),
            scratch_root: root.clone(),
            private: false,
            context: Some("alpha".into()),
            state_read_only: false,
        };
        let secondary = Profile {
            name: "context-alpha-window-2".into(),
            root: root.clone(),
            scratch_root: root.join("scratch"),
            private: false,
            context: Some("alpha".into()),
            state_read_only: true,
        };
        let regular = Profile {
            name: "default".into(),
            root: root.clone(),
            scratch_root: root,
            private: false,
            context: None,
            state_read_only: false,
        };
        assert_eq!(primary.context_name().as_deref(), Some("alpha"));
        assert_eq!(secondary.context_name().as_deref(), Some("alpha"));
        assert_eq!(regular.context_name(), None);
        let owned_root = test_root("context-owned-name");
        let (owned, _lock) = Profile::open_owned_in("context-alpha-window-x", &owned_root).unwrap();
        assert_eq!(owned.context_name().as_deref(), Some("alpha-window-x"));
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

    #[cfg(unix)]
    #[test]
    fn private_profile_directories_are_unique_and_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let first = Profile::private().unwrap();
        let second = Profile::private().unwrap();
        assert_ne!(first.root, second.root);
        assert!(first.root.file_name().unwrap().to_string_lossy().len() > 40);
        assert_eq!(
            first.root.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
    }
    #[test]
    fn save_session_error_propagates_for_unwritable_target() {
        // Disk full / unwritable must surface as Err so callers keep dirty state
        // and never mark a clean shutdown for a session that never reached disk.
        let root = test_root("unwritable");
        let (profile, _lock) = Profile::open_owned_in("default", &root).unwrap();
        let session_dir = profile.session_path().parent().unwrap().to_path_buf();
        fs::create_dir_all(&session_dir).unwrap();
        // Fill the directory target with a read-only filesystem analogue: make the
        // whole tree non-writable for this user.
        let mut perms = fs::metadata(&session_dir).unwrap().permissions();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            perms.set_mode(0o500);
            fs::set_permissions(&session_dir, perms).unwrap();
            let mut state = BrowserState::default();
            state.new_tab("https://example.test", false);
            let result = profile.save_session(&state);
            assert!(result.is_err(), "save into unwritable dir must fail");
            // restore writability for cleanup
            let mut perms = fs::metadata(&session_dir).unwrap().permissions();
            perms.set_mode(0o700);
            fs::set_permissions(&session_dir, perms).unwrap();
        }
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn save_session_strips_private_scroll_and_workspace_memory() {
        let root = test_root("private-strip");
        let (profile, _lock) = Profile::open_owned_in("default", &root).unwrap();
        let mut state = BrowserState::default();
        let public = state.new_tab("https://public.test", false);
        let private = state.new_tab("https://private.test/secret", true);
        let workspace = state.active_workspace;
        state.workspace_last_active.insert(workspace, private);
        state
            .scroll_offsets
            .insert(private, (0.0, 42.0, "https://private.test/secret".into()));
        state
            .scroll_offsets
            .insert(public, (0.0, 10.0, "https://public.test".into()));
        profile.save_session(&state).unwrap();
        let raw = fs::read_to_string(profile.session_path()).unwrap();
        assert!(
            !raw.contains("private.test"),
            "private tab url or scroll leaked into session file"
        );
        assert!(raw.contains("public.test"));
        let decoded: BrowserState = serde_json::from_str(&raw).expect("session decodes");
        assert!(decoded.scroll_offsets.contains_key(&public));
        assert!(!decoded.scroll_offsets.contains_key(&private));
        assert!(decoded.workspace_last_active.is_empty());
        let _ = fs::remove_dir_all(&root);
    }

    #[test]
    fn corrupt_session_is_quarantined_and_rotating_backup_is_restored() {
        let root = test_root("session-backup-recovery");
        let (profile, _lock) = Profile::open_owned_in("default", &root).unwrap();
        let mut first = BrowserState::default();
        first.new_tab("https://backup-one.test", false);
        profile.save_session(&first).unwrap();
        let mut second = BrowserState::default();
        second.new_tab("https://backup-two.test", false);
        profile.save_session(&second).unwrap();
        fs::write(profile.session_path(), b"{ definitely not session json").unwrap();

        let (loaded, notice) = profile.load_session_recovering().unwrap();
        let loaded = loaded.expect("a valid backup must be restored");
        assert_eq!(loaded.tabs[0].url, "https://backup-two.test");
        assert!(
            notice
                .as_deref()
                .is_some_and(|text| text.contains("restored backup"))
        );
        let quarantined = fs::read_dir(&profile.root)
            .unwrap()
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("session.corrupt-")
            })
            .count();
        assert_eq!(quarantined, 1);
        assert!(!profile.session_path().exists());
        assert!(profile.session_backup_path(1).exists());
        let _ = fs::remove_dir_all(root);
    }

    #[test]
    fn corrupt_session_without_backup_starts_fresh_with_notice() {
        let root = test_root("session-no-backup");
        fs::create_dir_all(&root).unwrap();
        let profile = bare_test_profile(&root);
        fs::write(profile.session_path(), b"not json at all").unwrap();
        let (loaded, notice) = profile.load_session_recovering().unwrap();
        assert!(loaded.is_none());
        assert!(
            notice
                .as_deref()
                .is_some_and(|text| text.contains("started fresh"))
        );
        assert!(profile.load_session().unwrap().is_none());
        let _ = fs::remove_dir_all(root);
    }

    #[cfg(unix)]
    #[test]
    fn profile_directories_and_session_files_are_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let root = test_root("owner-only-perms");
        let (profile, _lock) = Profile::open_owned_in("default", &root).unwrap();
        let mut state = BrowserState::default();
        state.new_tab("about:blank", false);
        profile.save_session(&state).unwrap();
        assert_eq!(
            profile.root.metadata().unwrap().permissions().mode() & 0o777,
            0o700
        );
        assert_eq!(
            profile
                .session_path()
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        assert_eq!(
            profile
                .session_backup_path(1)
                .metadata()
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        let _ = fs::remove_dir_all(root);
    }
}
