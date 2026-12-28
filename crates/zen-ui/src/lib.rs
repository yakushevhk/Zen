//! Native GPUI browser chrome.

mod design;

pub use design::install_theme;

use std::cell::{Cell, RefCell};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use ely_core::buttons::{ButtonVariant, IconButton};
use ely_core::forms::{Checkbox, Choice, Input, InputEvent, Select, TextInput};
use ely_core::motion::Spinner;
use ely_core::overlays::Dialog;
use ely_core::primitives::{DragGhost, FocusScope, Icon, IconName};
use ely_core::theme::{ActiveTheme, ControlSize, IconSize, Mode, Theme};
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use gpui::{
    Animation, AnimationExt, App, ClickEvent, Context, DragMoveEvent, EmptyView, Entity,
    FocusHandle, Focusable, ImageSource, KeyDownEvent, KeyUpEvent, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, Render, RenderImage, ResizeEdge, ScrollDelta, ScrollEvent,
    Subscription, Window, actions, div, ease_out_quint, img, prelude::*, px,
};
use image::Frame;
use smallvec::SmallVec;
use zen_engine::{
    EngineConfig, EngineEvent, EngineLoadStatus, EngineRuntime, normalized_origin,
    parse_security_env_from_process, servo, valid_favicon_rgba,
};
use zen_profiles::{ImportOptions, Profile};
use zen_state::{
    BrowserState, CompactMode, DownloadState, LoadState, PermissionDecision, SplitLayout, Tab,
    TabGroup, TabId, TabLifecycle, ThemeMode, normalize_url_or_search,
};

actions!(
    zen_browser,
    [
        NewTab,
        CloseTab,
        CloseWindow,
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
        MuteTabMedia,
        ShowHistory,
        ShowDownloads,
        FindInPage,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        SplitHorizontal,
        SplitVertical,
        SplitGrid,
        NewEmptySplit,
        Unsplit,
        CloseOverlays,
        AddressSuggestionUp,
        AddressSuggestionDown,
        TogglePin,
        CloseAllUnpinned,
        ToggleFloatingSidebar,
        NextWorkspace,
        PreviousWorkspace,
        SelectWorkspace1,
        SelectWorkspace2,
        SelectWorkspace3,
        SelectWorkspace4,
        SelectWorkspace5,
        SelectWorkspace6,
        SelectWorkspace7,
        SelectWorkspace8,
        SelectWorkspace9,
        SelectWorkspace10,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectLastTab,
        CopyUrl,
        CopyMarkdownUrl,
        ExpandGlance,
        NewPrivateWindow,
        NewIsolatedProfileWindow,
        NewBlankWindow,
        NewLittleWindow,
        OpenSettings,
        FindNext,
        FindPrevious,
        ClearRecentHistory,
        ShowBookmarks,
        ForceReload,
        ToggleReader,
        GoHome,
        ToggleWindowFullscreen,
    ]
);

pub const SIDEBAR_DEFAULT_WIDTH: f32 = design::RAIL_WIDTH_DEFAULT;
pub const SIDEBAR_MIN_WIDTH: f32 = design::RAIL_WIDTH_MIN;
pub const SIDEBAR_MAX_WIDTH: f32 = design::RAIL_WIDTH_MAX;
pub const CONTENT_MARGIN: f32 = design::CONTENT_SEPARATION;
const WARNING_STRIP_HEIGHT: f32 = 30.0;
const TOOLBAR_HEIGHT: f32 = design::EXPANDED_TOOLBAR_HEIGHT;
const WORKSPACE_CREATE_COLORS: [&str; 5] = ["#8b8b93", "#7990aa", "#7f9f88", "#a58a79", "#987f9f"];
const WORKSPACE_CREATE_ICONS: [&str; 6] = ["folder", "layers", "rocket", "book", "code", "home"];

fn file_signature(path: &std::path::Path) -> Option<(u128, u64)> {
    let metadata = std::fs::metadata(path).ok()?;
    let modified = metadata
        .modified()
        .ok()?
        .duration_since(UNIX_EPOCH)
        .ok()?
        .as_nanos();
    Some((modified, metadata.len()))
}

fn readonly_state_fingerprint(state: &BrowserState) -> String {
    let tabs: Vec<_> = state
        .tabs
        .iter()
        .map(|tab| {
            (
                tab.id,
                tab.url.clone(),
                tab.workspace,
                tab.pinned,
                tab.essential,
                tab.group.clone(),
                tab.custom_label.clone(),
            )
        })
        .collect();
    let workspaces: Vec<_> = state
        .workspaces
        .iter()
        .map(|workspace| {
            (
                workspace.id,
                workspace.name.clone(),
                workspace.color.clone(),
                workspace.icon.clone(),
            )
        })
        .collect();
    let bookmarks: Vec<_> = state
        .bookmarks
        .iter()
        .map(|bookmark| {
            (
                bookmark.id.clone(),
                bookmark.url.clone(),
                bookmark.title.clone(),
                bookmark.folder.clone(),
            )
        })
        .collect();
    let history: Vec<_> = state
        .history
        .iter()
        .map(|entry| (entry.url.clone(), entry.private))
        .collect();
    let settings = serde_json::to_string(&state.settings).unwrap_or_default();
    serde_json::to_string(&(
        state.active_tab,
        state.active_workspace,
        tabs,
        workspaces,
        bookmarks,
        history,
        settings,
    ))
    .unwrap_or_default()
}

fn reduced_motion_from_signals(
    env_value: Option<&str>,
    gsettings_animations: Option<&str>,
) -> bool {
    env_value == Some("1") || gsettings_animations.is_some_and(|value| value.trim() == "false")
}

pub fn detect_reduced_motion() -> bool {
    let env_value = std::env::var("ZEN_REDUCED_MOTION").ok();
    // GNOME/GTK expose reduced motion as disabled interface animations.
    let gsettings = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "enable-animations"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_string());
    reduced_motion_from_signals(env_value.as_deref(), gsettings.as_deref())
}

fn address_matches_entries(
    query: &str,
    tabs: &[Tab],
    bookmarks: &[zen_state::Bookmark],
    history: &[zen_state::HistoryEntry],
) -> Vec<(String, String)> {
    let query = query.trim().to_lowercase();
    if query.len() < 2 {
        return Vec::new();
    }
    let mut matches: Vec<(String, String)> = Vec::new();
    for tab in tabs {
        let title = tab.display_title().to_string();
        if title.to_lowercase().contains(&query) || tab.url.to_lowercase().contains(&query) {
            matches.push((title, tab.url.clone()));
        }
    }
    for bookmark in bookmarks.iter().rev() {
        if bookmark.title.to_lowercase().contains(&query)
            || bookmark.url.to_lowercase().contains(&query)
        {
            matches.push((bookmark.title.clone(), bookmark.url.clone()));
        }
    }
    for entry in history.iter().rev() {
        if entry.title.to_lowercase().contains(&query) || entry.url.to_lowercase().contains(&query)
        {
            matches.push((entry.title.clone(), entry.url.clone()));
        }
    }
    matches.sort_by_key(|(_, url)| !url.starts_with("https://"));
    let mut seen = HashSet::new();
    matches.retain(|(_, url)| seen.insert(url.clone()));
    matches.truncate(7);
    matches
}

fn palette_layout(viewport_h: f32) -> (f32, f32) {
    let top = if viewport_h < 500.0 { 24.0 } else { 72.0 };
    let max_h = (viewport_h - top - 150.0).clamp(90.0, 320.0);
    (top, max_h)
}

fn clamped_menu_x(pane_x: f32, pane_w: f32, menu_w: f32, viewport_right: f32, min_x: f32) -> f32 {
    let right_edge = pane_x + pane_w;
    (right_edge - menu_w - 4.0)
        .max(pane_x + 4.0)
        .min((viewport_right - menu_w - 4.0).max(min_x))
}

fn glance_overlay_size(viewport_w: f32, viewport_h: f32) -> (f32, f32) {
    let width = (viewport_w * (1.0 - design::GLANCE_MARGIN_RATIO * 2.0)).clamp(120.0, 1080.0);
    let height = (viewport_h * 0.72).clamp(120.0, 700.0);
    (width, height)
}

fn keyboard_input_target(glance: Option<TabId>, active: Option<TabId>) -> Option<TabId> {
    glance.or(active)
}

const GOOGLE_SEARCH_ENGINE: &str = "https://www.google.com/search?q=%s";
const BING_SEARCH_ENGINE: &str = "https://www.bing.com/search?q=%s";

fn search_engine_choice_id(template: &str) -> &'static str {
    if template == GOOGLE_SEARCH_ENGINE {
        "google"
    } else if template == BING_SEARCH_ENGINE {
        "bing"
    } else {
        "duckduckgo"
    }
}

fn search_engine_template(id: &str) -> &'static str {
    match id {
        "google" => GOOGLE_SEARCH_ENGINE,
        "bing" => BING_SEARCH_ENGINE,
        _ => zen_state::DEFAULT_SEARCH_ENGINE,
    }
}

fn recent_workspace_tab_order(recency: &[TabId], ordered: &[TabId]) -> Vec<TabId> {
    let live: HashSet<TabId> = ordered.iter().copied().collect();
    let mut result: Vec<TabId> = recency
        .iter()
        .copied()
        .filter(|id| live.contains(id))
        .collect();
    for id in ordered {
        if !result.contains(id) {
            result.push(*id);
        }
    }
    result
}

fn next_tab_candidate(tabs: &[TabId], active: Option<TabId>, direction: isize) -> Option<TabId> {
    if tabs.is_empty() {
        return None;
    }
    let current = active
        .and_then(|active| tabs.iter().position(|id| *id == active))
        .unwrap_or(0) as isize;
    let next = (current + direction).rem_euclid(tabs.len() as isize) as usize;
    tabs.get(next).copied()
}

fn find_bar_width(viewport_w: f32) -> f32 {
    (viewport_w - 48.0).clamp(180.0, 420.0)
}

pub fn find_count_script(query: &str) -> String {
    let quoted = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        "(() => {{ \
            const q = {quoted}; \
            const hay = (document.body?.innerText || '').toLowerCase(); \
            const needle = q.toLowerCase(); \
            const count = needle ? hay.split(needle).length - 1 : 0; \
            window.__zenFind = {{ q, i: -1 }}; \
            return count; \
        }})()"
    )
}

pub fn find_step_script(query: &str, backwards: bool) -> String {
    let quoted = serde_json::to_string(query).unwrap_or_else(|_| "\"\"".to_string());
    let direction = if backwards { -1 } else { 1 };
    format!(
        "(() => {{ \
            const q = {quoted}; \
            if (!q || !document.body) return 0; \
            const needle = q.toLowerCase(); \
            const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT); \
            const matches = []; \
            let node; \
            while ((node = walker.nextNode())) {{ \
                const text = (node.nodeValue || '').toLowerCase(); \
                let idx = 0; \
                while ((idx = text.indexOf(needle, idx)) !== -1) {{ \
                    matches.push([node, idx]); \
                    idx += Math.max(needle.length, 1); \
                }} \
            }} \
            if (!matches.length) return 0; \
            const state = window.__zenFind && window.__zenFind.q === q \
                ? window.__zenFind \
                : {{ q, i: -1 }}; \
            if (state.i < 0) {{ \
                state.i = {direction} === 1 ? 0 : matches.length - 1; \
            }} else {{ \
                state.i = (state.i + {direction} + matches.length) % matches.length; \
            }} \
            window.__zenFind = state; \
            const [target, offset] = matches[state.i]; \
            const range = document.createRange(); \
            range.setStart(target, offset); \
            range.setEnd(target, Math.min(offset + q.length, (target.nodeValue || '').length)); \
            const selection = document.getSelection(); \
            if (selection) {{ \
                selection.removeAllRanges(); \
                selection.addRange(range); \
            }} \
            if (target.parentElement && target.parentElement.scrollIntoView) {{ \
                target.parentElement.scrollIntoView({{ block: 'nearest' }}); \
            }} \
            return matches.length; \
        }})()"
    )
}

fn find_response_applies(
    response_generation: u64,
    current_generation: u64,
    response_tab: zen_state::TabId,
    active_tab: Option<zen_state::TabId>,
) -> bool {
    response_generation == current_generation && active_tab == Some(response_tab)
}
const MAX_PENDING_MOUSE_INPUTS: usize = 256;
const MAX_LIVE_BACKGROUND_TABS: usize = 8;

type PendingMouseInputs = std::collections::VecDeque<(TabId, servo::InputEvent)>;

fn push_bounded_mouse_input(queue: &mut PendingMouseInputs, tab: TabId, event: servo::InputEvent) {
    let is_move = matches!(event, servo::InputEvent::MouseMove(_));
    if queue.len() >= MAX_PENDING_MOUSE_INPUTS {
        let removal = queue
            .iter()
            .position(|(_, queued)| matches!(queued, servo::InputEvent::MouseMove(_)));
        if let Some(index) = removal {
            queue.remove(index);
        } else if is_move {
            return;
        } else {
            queue.pop_front();
        }
    }
    queue.push_back((tab, event));
}

type SuspensionCheckCell = Rc<RefCell<Option<Result<String, String>>>>;
/// In-flight suspension check: result cell, visibility epoch and URL captured when the
/// check started. The check is only allowed to close the tab if none of them changed.
type SuspensionCheckEntry = (SuspensionCheckCell, u64, String, std::time::Instant);

/// A suspension safety check that never answers within this budget is treated as
/// blocked: the tab is kept awake, never force-discarded.
pub const SUSPENSION_CHECK_TIMEOUT: Duration = Duration::from_secs(10);

/// A stored scroll offset only applies to the exact document URL it was
/// captured from; anything else must never consume or apply it.
fn scroll_offset_for_url(
    stored: Option<&(f64, f64, String)>,
    current_url: Option<&str>,
) -> Option<(f64, f64)> {
    stored.and_then(|(x, y, url)| (Some(url.as_str()) == current_url).then_some((*x, *y)))
}

/// Where a beforeunload request should go, decided purely so the consent
/// scoping rules are regression-testable: explicit force consent only applies
/// while the exact close it authorizes is still in flight; a hibernation close
/// without consent is always denied so the tab stays live; anything else takes
/// the normal interactive dialog path.
#[derive(Debug, PartialEq, Eq)]
enum UnloadOutcome {
    AllowConfirmedClose,
    DenyHibernationClose,
    Interactive,
}

fn unload_request_outcome(force_consent: bool, close_in_flight: bool) -> UnloadOutcome {
    if close_in_flight && force_consent {
        UnloadOutcome::AllowConfirmedClose
    } else if close_in_flight {
        UnloadOutcome::DenyHibernationClose
    } else {
        UnloadOutcome::Interactive
    }
}

/// A suspension check may only close its tab while this returns false: the opt-in was
/// not turned off, no visibility change (tab activation/split/unsplit) happened since
/// the check started, and the tab did not navigate.
fn suspension_check_is_stale(
    enabled: bool,
    current_epoch: u64,
    check_epoch: u64,
    current_url: Option<&str>,
    check_url: &str,
) -> bool {
    !enabled || current_epoch != check_epoch || current_url != Some(check_url)
}

fn auto_hibernation_enabled(settings_enabled: bool) -> bool {
    settings_enabled
        || std::env::var("ZEN_HIBERNATE_INACTIVE")
            .ok()
            .is_some_and(|value| value == "1" || value == "true")
}

fn max_live_background_tabs() -> usize {
    std::env::var("ZEN_MAX_LIVE_BACKGROUND_TABS")
        .ok()
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(MAX_LIVE_BACKGROUND_TABS)
}

fn choose_hibernation_candidates(
    recency: &[TabId],
    live: &HashSet<TabId>,
    visible: &HashSet<TabId>,
    excluded: &HashSet<TabId>,
    max_live_background: usize,
) -> Vec<TabId> {
    let mut live_background = 0;
    let mut candidates = Vec::new();
    for tab in recency {
        if !live.contains(tab) || visible.contains(tab) {
            continue;
        }
        live_background += 1;
        if live_background > max_live_background && !excluded.contains(tab) {
            candidates.push(*tab);
        }
    }
    candidates
}

// Best-effort in-page heuristic, not engine-verified dirty state. It combines the
// document-start mutation-event counter injected through Servo's UserContentManager
// (zen_engine::DIRTY_TRACKER_SCRIPT) with a point-in-time DOM snapshot. Limits:
// the tracker lives in the page realm so a page can tamper with it; programmatic
// value writes fire no events and are only caught by the snapshot; state mutated
// after the check but before close cannot be observed. Hidden tabs receive no user
// input, so the user-typing race is closed, but script-driven mutation is not.
pub const SUSPENSION_SAFETY_SCRIPT: &str = r#"(() => {
  try {
    const inspect = (doc, depth) => {
      let unknown = false;
      const win = doc.defaultView;
      const mutated = !!(win && win.__zenMutationEvents > 0);
      const media = [...doc.querySelectorAll('audio,video')].some((el) => el.currentTime > 0 && !el.ended);
      const dirty = [...doc.querySelectorAll('input,textarea,select')].some((el) => {
        if (el.tagName === 'SELECT') {
          const options = [...el.options];
          let initial = options.findIndex((option) => option.defaultSelected);
          if (!el.multiple && initial < 0) initial = options.findIndex((option) => !option.disabled);
          return options.some((option, index) => option.selected !== (el.multiple ? option.defaultSelected : index === initial));
        }
        if (el.type === 'checkbox' || el.type === 'radio') return el.checked !== el.defaultChecked;
        return el.value !== el.defaultValue;
      });
      const editable = [...doc.querySelectorAll('[contenteditable]')].some((el) => el.isContentEditable && el.textContent.trim().length > 0 && mutated);
      let childMedia = false;
      let childDirty = false;
      let childEditable = false;
      if (depth < 4) {
        for (const frame of doc.querySelectorAll('iframe,frame')) {
          try {
            const child = frame.contentDocument;
            if (!child) {
              unknown = true;
            } else {
              const result = inspect(child, depth + 1);
              childMedia ||= result.media;
              childDirty ||= result.dirty;
              childEditable ||= result.editable;
              unknown ||= result.unknown;
            }
          } catch (error) {
            unknown = true;
          }
        }
      } else if (doc.querySelector('iframe,frame')) {
        unknown = true;
      }
      return { media: media || childMedia, dirty: mutated || dirty || childDirty, editable: editable || childEditable, unknown };
    };
    const result = inspect(document, 0);
    return `${result.media || result.dirty || result.editable || result.unknown ? 'blocked' : 'safe'}|${Math.round(window.scrollX || 0)}|${Math.round(window.scrollY || 0)}`;
  } catch (error) {
    return 'error|0|0';
  }
})()"#;

fn download_content_type_is_saveable_text(content_type: &str) -> bool {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    matches!(
        mime.as_str(),
        "text/plain" | "text/csv" | "application/json" | "application/xml" | "text/xml"
    )
}

fn download_content_type_is_browser_renderable(content_type: &str) -> bool {
    let mime = content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase();
    mime == "text/html"
        || mime == "application/xhtml+xml"
        || mime.starts_with("image/")
        || mime.starts_with("video/")
        || mime.starts_with("audio/")
}

fn download_file_name(url: &str) -> String {
    let segment = servo::ServoUrl::parse(url)
        .ok()
        .and_then(|url| {
            url.path_segments()
                .and_then(|mut segments| segments.next_back().map(str::to_owned))
        })
        .filter(|segment| !segment.trim().is_empty())
        .unwrap_or_else(|| "download.txt".into());
    let mut name: String = segment
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_') {
                ch
            } else {
                '_'
            }
        })
        .take(96)
        .collect();
    while name.starts_with('.') {
        name.remove(0);
    }
    if name.is_empty() {
        "download.txt".into()
    } else {
        name
    }
}

fn download_candidate(root: &std::path::Path, file_name: &str, index: usize) -> PathBuf {
    if index == 0 {
        return root.join(file_name);
    }
    let (stem, extension) = file_name
        .rsplit_once('.')
        .map_or((file_name, ""), |(stem, extension)| (stem, extension));
    if extension.is_empty() {
        root.join(format!("{stem} ({index})"))
    } else {
        root.join(format!("{stem} ({index}).{extension}"))
    }
}

fn write_unique_download_atomic(
    root: &std::path::Path,
    file_name: &str,
    bytes: &[u8],
) -> Result<PathBuf, String> {
    let temporary = root.join(format!(
        ".{file_name}.tmp-{}-{}",
        std::process::id(),
        uuid::Uuid::new_v4()
    ));
    let result = (|| {
        let mut file = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&temporary)
            .map_err(|error| format!("creating temporary download: {error}"))?;
        use std::io::Write as _;
        file.write_all(bytes)
            .map_err(|error| format!("writing temporary download: {error}"))?;
        file.sync_all()
            .map_err(|error| format!("syncing temporary download: {error}"))?;
        drop(file);
        for index in 0..1000 {
            let candidate = download_candidate(root, file_name, index);
            match std::fs::hard_link(&temporary, &candidate) {
                Ok(()) => {
                    let _ = std::fs::remove_file(&temporary);
                    if let Ok(directory) = std::fs::File::open(root) {
                        let _ = directory.sync_all();
                    }
                    return Ok(candidate);
                }
                Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
                Err(error) => return Err(format!("committing download: {error}")),
            }
        }
        Err("too many downloads use the same file name".into())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&temporary);
    }
    result
}

fn base64_decode(input: &str) -> Result<Vec<u8>, String> {
    let mut output = Vec::with_capacity(input.len() * 3 / 4);
    let mut buffer = 0u32;
    let mut bits = 0u8;
    for byte in input.bytes().filter(|byte| !byte.is_ascii_whitespace()) {
        if byte == b'=' {
            break;
        }
        let value = match byte {
            b'A'..=b'Z' => byte - b'A',
            b'a'..=b'z' => byte - b'a' + 26,
            b'0'..=b'9' => byte - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return Err(format!("invalid base64 byte {byte}")),
        };
        buffer = (buffer << 6) | u32::from(value);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            output.push(((buffer >> bits) & 0xff) as u8);
        }
    }
    Ok(output)
}

const DOWNLOAD_CHUNK_CHARS: usize = 64 * 1024;

fn download_text_prepare_script() -> &'static str {
    r#"(() => {
        try {
            const text = document.body ? (document.body.textContent || '') : '';
            if (!text.length) return 'ERROR:empty-text-document';
            window.__zenDownloadText = text;
            return 'LEN:' + String(text.length);
        } catch (error) {
            return 'ERROR:' + String(error);
        }
    })()"#
}

fn download_text_chunk_script(start: usize, end: usize) -> String {
    format!(
        r#"(() => {{
            try {{
                const text = window.__zenDownloadText;
                if (typeof text !== 'string') return 'ERROR:text-no-longer-available';
                let end = Math.min({end}, text.length);
                if (end < text.length && end > {start}) {{
                    const code = text.charCodeAt(end - 1);
                    if (code >= 0xd800 && code <= 0xdbff) end -= 1;
                }}
                if (end <= {start}) return 'ERROR:invalid-chunk-boundary';
                const encoded = btoa(unescape(encodeURIComponent(text.slice({start}, end))));
                return 'E' + String(end) + ':' + encoded;
            }} catch (error) {{
                return 'ERROR:' + String(error);
            }}
        }})()"#
    )
}

fn download_text_cleanup_script() -> &'static str {
    "window.__zenDownloadText = undefined; true"
}

fn parse_download_chunk_response(value: &str) -> Result<(usize, &str), String> {
    let (end_text, encoded) = value
        .split_once(':')
        .ok_or_else(|| "download chunk returned no boundary".to_string())?;
    let end = end_text
        .strip_prefix('E')
        .and_then(|end| end.parse::<usize>().ok())
        .ok_or_else(|| "download chunk returned an invalid boundary".to_string())?;
    Ok((end, encoded))
}

fn probe_content_type_script() -> &'static str {
    "document.contentType || ''"
}

fn drain_coalesced_mouse_inputs(queue: &mut PendingMouseInputs) -> Vec<(TabId, servo::InputEvent)> {
    let mut coalesced: Vec<(TabId, servo::InputEvent)> = Vec::new();
    for (tab, event) in queue.drain(..) {
        if matches!(event, servo::InputEvent::MouseMove(_))
            && let Some((last_tab, last_event)) = coalesced.last_mut()
            && *last_tab == tab
            && matches!(last_event, servo::InputEvent::MouseMove(_))
        {
            *last_event = event;
            continue;
        }
        coalesced.push((tab, event));
    }
    coalesced
}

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

struct SidebarWidthDrag {
    owner: gpui::EntityId,
    start_width: f32,
    right_sidebar: bool,
    anchor: Rc<Cell<Option<gpui::Pixels>>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ConnectionSecurity {
    HttpsUnknown,
    HttpInsecure,
    HttpLoopback,
    NonNetwork,
}

fn connection_security(url: &str) -> ConnectionSecurity {
    if url.starts_with("https://") {
        ConnectionSecurity::HttpsUnknown
    } else if url.starts_with("http://") {
        let loopback = servo::ServoUrl::parse(url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(str::to_owned))
            .is_some_and(|host| {
                let host = host
                    .trim_start_matches('[')
                    .trim_end_matches(']')
                    .trim_end_matches('.')
                    .to_ascii_lowercase();
                host == "localhost"
                    || host.ends_with(".localhost")
                    || host
                        .parse::<std::net::Ipv4Addr>()
                        .is_ok_and(|ip| ip.octets()[0] == 127)
                    || host
                        .parse::<std::net::Ipv6Addr>()
                        .is_ok_and(|ip| ip.is_loopback())
            });
        if loopback {
            ConnectionSecurity::HttpLoopback
        } else {
            ConnectionSecurity::HttpInsecure
        }
    } else {
        ConnectionSecurity::NonNetwork
    }
}

fn security_icon(security: ConnectionSecurity) -> IconName {
    match security {
        ConnectionSecurity::HttpsUnknown => IconName::Shield,
        ConnectionSecurity::HttpInsecure => IconName::TriangleAlert,
        ConnectionSecurity::HttpLoopback => IconName::Info,
        ConnectionSecurity::NonNetwork => IconName::Globe,
    }
}

fn display_url_host(url: &str) -> String {
    if url == "about:blank" {
        return "New tab".into();
    }
    servo::ServoUrl::parse(url)
        .ok()
        .map(|parsed| {
            let host = parsed
                .host_str()
                .unwrap_or_default()
                .trim_start_matches("www.");
            match parsed.port() {
                Some(port) => format!("{host}:{port}"),
                None if host.is_empty() => parsed.scheme().to_string(),
                None => host.to_string(),
            }
        })
        .filter(|host| !host.is_empty())
        .unwrap_or_else(|| "Local page".into())
}

fn civil_from_days(days_since_epoch: i64) -> (i64, u32, u32) {
    let z = days_since_epoch + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = mp + if mp < 10 { 3 } else { -9 };
    (
        year + if month <= 2 { 1 } else { 0 },
        month as u32,
        day as u32,
    )
}

fn history_day(timestamp_unix: i64) -> (i64, String) {
    let day = timestamp_unix.div_euclid(86_400);
    let (year, month, date) = civil_from_days(day);
    (day, format!("{year:04}-{month:02}-{date:02}"))
}

fn library_text_matches(query: &str, values: &[&str]) -> bool {
    let query = query.trim().to_lowercase();
    query.is_empty()
        || values
            .iter()
            .any(|value| value.to_lowercase().contains(&query))
}

fn inherited_private(state: &BrowserState, parent: TabId, window_private: bool) -> bool {
    window_private || state.tab(parent).is_some_and(|parent| parent.private)
}

fn history_is_private(state: &BrowserState, tab: TabId, window_private: bool) -> bool {
    window_private || state.tab(tab).is_none_or(|tab| tab.private)
}

/// Tracks user-visible traversal independently from Servo's optional history
/// delegate callback. Reloads do not duplicate entries; adjacent URL matches
/// are treated as traversal only when the chrome initiated that traversal,
/// while any other commit truncates forward entries as session history does.
fn record_navigation_history(
    history: &mut HashMap<TabId, (Vec<String>, usize)>,
    tab: TabId,
    url: &str,
    traversal: bool,
) {
    let (entries, current) = history.entry(tab).or_insert_with(|| (Vec::new(), 0));
    if entries.get(*current).is_some_and(|entry| entry == url) {
        return;
    }
    if traversal && *current > 0 && entries.get(*current - 1).is_some_and(|entry| entry == url) {
        *current -= 1;
        return;
    }
    if traversal && entries.get(*current + 1).is_some_and(|entry| entry == url) {
        *current += 1;
        return;
    }
    entries.truncate(*current + 1);
    entries.push(url.to_string());
    *current = entries.len() - 1;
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ClearTimeRange {
    All,
    Day,
    Hour,
}

#[derive(Clone, Debug)]
enum ClearRequestKind {
    AllData,
    ActiveSite(String),
    Permissions,
}

#[derive(Clone, Debug)]
struct ClearDataRequest {
    kind: ClearRequestKind,
    history: bool,
    bookmarks: bool,
    permissions: bool,
    site_data: bool,
    range: ClearTimeRange,
}

impl ClearDataRequest {
    fn all_data() -> Self {
        Self {
            kind: ClearRequestKind::AllData,
            history: true,
            bookmarks: false,
            permissions: true,
            site_data: true,
            range: ClearTimeRange::All,
        }
    }

    fn active_site(url: String) -> Self {
        Self {
            kind: ClearRequestKind::ActiveSite(url),
            history: false,
            bookmarks: false,
            permissions: false,
            site_data: true,
            range: ClearTimeRange::All,
        }
    }

    fn permissions() -> Self {
        Self {
            kind: ClearRequestKind::Permissions,
            history: false,
            bookmarks: false,
            permissions: true,
            site_data: false,
            range: ClearTimeRange::All,
        }
    }
}

/// An embedder control owned by exactly one tab and one document generation.
/// `id` is monotonically increasing so the rendered dialog can be bound to the
/// exact control instance instead of "whatever is first for the active tab".
struct OwnedControl {
    id: u64,
    generation: u64,
    control: servo::EmbedderControl,
}

const MAX_QUEUED_CONTROLS_PER_TAB: usize = 8;

#[derive(Clone, Debug)]
enum HistoryDeleteRequest {
    Url(String),
    Range {
        start_unix: i64,
        end_unix: i64,
        label: String,
    },
}

struct ImportConfirmation {
    path: PathBuf,
    staged: zen_profiles::StagedImport,
    import_settings: bool,
}

#[derive(Clone, Copy, Debug)]
struct TabMenuState {
    tab: TabId,
    x: f32,
    y: f32,
}

#[derive(Clone, Copy, Debug)]
struct WorkspaceMenuState {
    workspace: zen_state::WorkspaceId,
    x: f32,
    y: f32,
}

#[derive(Clone, Debug)]
struct DownloadRequest {
    tab: TabId,
    url: String,
    content_type: String,
    file_name: String,
    generation: u64,
}

type DownloadProbeCell = Rc<RefCell<Option<(u64, TabId, Result<String, String>)>>>;
type DownloadProbeEntry = (DownloadProbeCell, u64, String);
type DownloadTransferCell = Rc<RefCell<Option<(u64, Result<String, String>)>>>;

struct ActiveDownload {
    request: DownloadRequest,
    cell: DownloadTransferCell,
    text_length: Option<usize>,
    next_char: usize,
    bytes: Vec<u8>,
}

#[derive(Clone)]
struct ReaderDocument {
    tab: TabId,
    url: String,
    title: String,
    text: String,
    truncated: bool,
}

type ReaderResultCell = Rc<RefCell<Option<(u64, TabId, String, Result<String, String>)>>>;

pub struct BrowserView {
    profile: Profile,
    state: BrowserState,
    engine: Option<EngineRuntime>,
    engine_wake: UnboundedSender<()>,
    engine_error: Option<String>,
    content_unsandboxed: bool,
    remote_unsafe_allowed: bool,
    sandbox_requested: bool,
    invalid_security_flags: Vec<String>,
    address: Entity<TextInput>,
    palette_input: Entity<TextInput>,
    palette_selection: usize,
    palette_scroll: gpui::ScrollHandle,
    find_input: Entity<TextInput>,
    prompt_input: Entity<TextInput>,
    workspace_name_input: Entity<TextInput>,
    tab_name_input: Entity<TextInput>,
    library_input: Entity<TextInput>,
    settings_input: Entity<TextInput>,
    bookmark_title_input: Entity<TextInput>,
    bookmark_url_input: Entity<TextInput>,
    bookmark_folder_input: Entity<TextInput>,
    web_focus: FocusHandle,
    frame_cache: HashMap<TabId, Arc<RenderImage>>,
    favicon_cache: HashMap<TabId, Arc<RenderImage>>,
    navigation_history: HashMap<TabId, (Vec<String>, usize)>,
    pending_history_traversal: HashMap<TabId, String>,
    pending_navigation_rollback: HashMap<TabId, String>,
    show_palette: bool,
    show_menu: bool,
    tab_menu: Option<TabMenuState>,
    workspace_menu: Option<WorkspaceMenuState>,
    workspace_editing: Option<zen_state::WorkspaceId>,
    workspace_create_open: bool,
    workspace_create_editing: Option<zen_state::WorkspaceId>,
    workspace_create_color_index: usize,
    workspace_create_icon_index: usize,
    tab_renaming: Option<TabId>,
    workspace_delete_confirmation: Option<zen_state::WorkspaceId>,
    pane_layout_menu: Option<TabId>,
    split_picker_open: bool,
    library_query: String,
    settings_query: String,
    library_open_last: bool,
    settings_open_last: bool,
    bookmark_editing: Option<String>,
    bookmark_focus_pending: bool,
    history_delete_confirmation: Option<HistoryDeleteRequest>,
    show_history: bool,
    show_downloads: bool,
    show_bookmarks: bool,
    show_settings: bool,
    find_visible: bool,
    find_matches: Option<usize>,
    find_result: Rc<RefCell<Option<(u64, TabId, usize)>>>,
    find_generation: u64,
    find_failed: bool,
    find_query_text: String,
    reader_document: Option<ReaderDocument>,
    reader_result: ReaderResultCell,
    reader_generation: u64,
    status: String,
    status_clear_scheduled_for: Option<String>,
    content_size: (u32, u32),
    viewport_width: f32,
    viewport_height: f32,
    pane_sizes: HashMap<TabId, (u32, u32, u32)>,
    pane_visibility: HashMap<TabId, bool>,
    panes: Vec<Pane>,
    _glance: Option<TabId>,
    glance_url: Option<String>,
    glance_opener: Option<TabId>,
    split_selection: Vec<TabId>,
    permission_request: Option<(TabId, String, String, servo::PermissionRequest)>,
    clear_confirmation: Option<ClearDataRequest>,
    import_confirmation: Option<ImportConfirmation>,
    download_confirmation: Option<DownloadRequest>,
    saveable_text_download: Option<DownloadRequest>,
    download_probes: HashMap<TabId, DownloadProbeEntry>,
    active_download: Option<ActiveDownload>,
    address_query: String,
    address_selection: usize,
    embedder_controls: HashMap<TabId, Vec<OwnedControl>>,
    next_control_id: u64,
    tab_document_generation: HashMap<TabId, u64>,
    presented_control: Option<(u64, TabId)>,
    inflight_file_picker: Option<(u64, TabId, u64)>,
    last_prompt_seeded: Option<u64>,
    unload_dialog: Option<(TabId, servo::AllowOrDenyRequest)>,
    pending_mouse_inputs: std::collections::VecDeque<(TabId, servo::InputEvent)>,
    mouse_flush_scheduled: bool,
    animating_tabs: HashSet<TabId>,
    animation_pump_scheduled: bool,
    tab_recency: Vec<TabId>,
    suspension_checks: HashMap<TabId, SuspensionCheckEntry>,
    visibility_epoch: u64,
    suspension_blocked: HashSet<TabId>,
    /// Tabs currently being closed by hibernation. If any of them triggers a
    /// beforeunload round trip, the unload is denied so the tab survives.
    suspending_tabs: HashSet<TabId>,
    /// Tabs the user explicitly asked to sleep. Manual sleep runs the same safety
    /// probe, but a blocked verdict asks the user instead of silently skipping.
    manual_sleep: HashSet<TabId>,
    /// Tabs whose sleeping-tab restore was interrupted before completion: the
    /// preserved scroll offset is consumed exactly once by the first successful
    /// reload of the same URL, never by unrelated later loads.
    restore_retry_pending: HashSet<TabId>,
    keyboard_shift_pressed: bool,
    keyboard_control_pressed: bool,
    keyboard_alt_pressed: bool,
    prompt_focus_pending: Option<u64>,
    empty_split_focus_pending: Option<TabId>,
    /// Tabs whose sleep was explicitly confirmed by the user after being told
    /// page state would be lost; their beforeunload is the user's leave decision.
    force_sleep: HashSet<TabId>,
    /// Tab waiting on the user's explicit confirmation that sleeping discards
    /// page state the probe could not guarantee.
    sleep_confirmation: Option<TabId>,
    sleep_confirmation_scroll: Option<(f64, f64)>,
    state_dirty: bool,
    state_save_scheduled: bool,
    readonly_snapshot_signature: Option<(u128, u64)>,
    readonly_snapshot_checked: Option<Instant>,
    readonly_local_mutations: bool,
    readonly_baseline_fingerprint: Option<String>,
    readonly_poll_scheduled: bool,
    save_failure_count: u32,
    web_notifications: std::collections::VecDeque<(String, String)>,
    web_fullscreen: bool,
    compact_hover: bool,
    compact_hover_generation: u64,
    warning_expanded: bool,
    system_dark: bool,
    private: bool,
    crash_recovery: bool,
    _subscriptions: Vec<Subscription>,
}

fn resize_handle(
    id: &'static str,
    edge: ResizeEdge,
    cursor: gpui::CursorStyle,
) -> gpui::Stateful<gpui::Div> {
    let base = div().id(id).absolute().cursor(cursor).on_mouse_down(
        MouseButton::Left,
        move |_, window, _| {
            window.start_window_resize(edge);
        },
    );
    match edge {
        ResizeEdge::Top => base.top(px(0.0)).left(px(8.0)).right(px(8.0)).h(px(5.0)),
        ResizeEdge::Bottom => base.bottom(px(0.0)).left(px(8.0)).right(px(8.0)).h(px(5.0)),
        ResizeEdge::Left => base.left(px(0.0)).top(px(8.0)).bottom(px(8.0)).w(px(5.0)),
        ResizeEdge::Right => base.right(px(0.0)).top(px(8.0)).bottom(px(8.0)).w(px(5.0)),
        ResizeEdge::TopLeft => base.left(px(0.0)).top(px(0.0)).size(px(8.0)),
        ResizeEdge::TopRight => base.right(px(0.0)).top(px(0.0)).size(px(8.0)),
        ResizeEdge::BottomLeft => base.left(px(0.0)).bottom(px(0.0)).size(px(8.0)),
        ResizeEdge::BottomRight => base.right(px(0.0)).bottom(px(0.0)).size(px(8.0)),
    }
}

impl BrowserView {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        profile: Profile,
        mut state: BrowserState,
        private: bool,
        preload_tabs: bool,
        crashed: bool,
        startup_notice: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let window_title = if private {
            "Zen Rust Private (experimental)".to_string()
        } else if let Some(context) = profile.context_name() {
            format!("Zen Rust separate profile {context} prototype (experimental)")
        } else {
            "Zen Rust (experimental)".to_string()
        };
        window.set_window_title(&window_title);
        if state.tabs.is_empty() {
            state.new_tab("about:blank", private);
        }
        if state.active_tab.is_none() {
            state.active_tab = state.tabs.last().map(|tab| tab.id);
        }
        if !preload_tabs {
            let mut initially_live = HashSet::new();
            if let Some(active) = state.active_tab {
                initially_live.insert(active);
                if let Some(group) = state.split_for_tab(active) {
                    initially_live.extend(group.tabs.iter().copied());
                }
            }
            for tab in &mut state.tabs {
                if !initially_live.contains(&tab.id) && tab.lifecycle != TabLifecycle::Crashed {
                    tab.lifecycle = TabLifecycle::Suspended;
                }
            }
        }

        let mut config = EngineConfig {
            config_dir: profile
                .prepare_engine_dir()
                .unwrap_or_else(|_| profile.engine_config_dir()),
            temporary_storage: private,
            ..EngineConfig::default()
        };
        if std::env::var("ZEN_DISABLE_MULTIPROCESS").is_ok() {
            config.multiprocess = false;
        }
        // Strict tri-state security flags: absent or any value other than
        // exactly "1" means off; invalid values are surfaced in the warning
        // strip instead of being silently interpreted as opt-in.
        let security_flags = parse_security_env_from_process();
        // Contradictory flags are a configuration error: fail closed by refusing
        // engine startup rather than guessing which one the operator meant.
        let contradictory_sandbox_flags = security_flags.contradictory_sandbox_flags();
        if security_flags.sandbox_requested && !security_flags.sandbox_disabled {
            config.sandbox = true;
        }
        config.allow_remote_unsandboxed = security_flags.allow_remote_unsandboxed;
        for notice in &security_flags.invalid {
            log::warn!("security flag ignored: {notice}");
        }
        let sandbox_requested = security_flags.sandbox_requested;
        let invalid_security_flags = security_flags.invalid;
        // Attested-not-requested posture: there is no mechanism to verify that
        // the upstream Linux sandbox actually confined a content process, so
        // even a requested sandbox never attests as active and the warning
        // strip always reflects the unverified (unsandboxed) posture.
        let content_unsandboxed = true;
        let remote_unsafe_allowed = config.allow_remote_unsandboxed;

        let dark = match state.settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            ),
        };
        Theme::set_mode_now(if dark { Mode::Dark } else { Mode::Light }, cx);
        let (wake_sender, wake_receiver) = unbounded();
        let engine_wake = wake_sender.clone();
        let engine = if contradictory_sandbox_flags {
            log::error!(
                "ZEN_ENABLE_SANDBOX and ZEN_DISABLE_SANDBOX are both set; refusing engine startup (fail-closed)"
            );
            None
        } else {
            match EngineRuntime::new(config, wake_sender) {
                Ok(engine) => Some(engine),
                Err(error) => {
                    log::error!("engine init failed: {error:#}");
                    None
                }
            }
        };
        if let Some(engine) = &engine {
            // `dark` is already the effective value for every mode; passing it only
            // for System previously made explicit Dark pages render light.
            engine.theme(dark);
        }
        let engine_error = if engine.is_none() {
            Some(
                if contradictory_sandbox_flags {
                    "Contradictory sandbox flags: ZEN_ENABLE_SANDBOX and ZEN_DISABLE_SANDBOX are both set. Unset one of them and restart."
                } else {
                    "Servo engine failed to initialize; browser chrome is running without web content."
                }
                .to_string(),
            )
        } else {
            None
        };
        let mut wake_receiver = wake_receiver;
        cx.spawn(async move |this, cx| {
            while wake_receiver.next().await.is_some() {
                while wake_receiver.try_recv().is_ok() {}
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
        let prompt_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Response")
                .label("Web page prompt")
        });
        let workspace_name_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Workspace name")
                .label("Workspace name")
        });
        let tab_name_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Tab label")
                .label("Tab label")
        });
        let library_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Filter library")
                .label("Filter library")
        });
        let settings_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Search settings")
                .label("Search settings")
        });
        let bookmark_title_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Bookmark title")
                .label("Bookmark title")
        });
        let bookmark_url_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("https://example.invalid/")
                .label("Bookmark URL")
        });
        let bookmark_folder_input = cx.new(|cx| {
            TextInput::new(window, cx)
                .placeholder("Folder")
                .label("Bookmark folder")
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
                    this.address_selection = 0;
                    cx.notify();
                }
                if *event == InputEvent::Submit {
                    let text = input.read(cx).text().to_string();
                    let matches = this.address_matches(&text);
                    let target = if this.address_selection > 0 {
                        matches
                            .get(this.address_selection - 1)
                            .map(|(_, url)| url.clone())
                            .unwrap_or(text)
                    } else {
                        text
                    };
                    this.address_query.clear();
                    this.address_selection = 0;
                    this.navigate_active(&target, cx);
                }
            }),
        );
        subscriptions.push(
            cx.subscribe(&find_input, |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    let query = input.read(cx).text().to_string();
                    this.find_query_text = query.clone();
                    this.find_in_page(&query);
                } else if *event == InputEvent::Submit {
                    // Enter steps to the next match instead of restarting the search.
                    this.find_step(false);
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
        subscriptions.push(
            cx.subscribe(&library_input, |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    this.library_query = input.read(cx).text().to_string();
                    cx.notify();
                } else if *event == InputEvent::Submit {
                    this.open_first_library_match(cx);
                }
            }),
        );
        subscriptions.push(
            cx.subscribe(&settings_input, |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    this.settings_query = input.read(cx).text().to_string();
                    cx.notify();
                }
            }),
        );
        subscriptions.push(cx.subscribe(
            &workspace_name_input,
            |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Changed {
                    cx.notify();
                } else if *event == InputEvent::Submit {
                    if this.workspace_create_open {
                        this.submit_workspace_create(cx);
                    } else if this.workspace_editing.is_some() {
                        let name = input.read(cx).text().to_string();
                        this.confirm_workspace_rename(&name, cx);
                    }
                }
            },
        ));
        subscriptions.push(
            cx.subscribe(&tab_name_input, |this, input, event: &InputEvent, cx| {
                if *event == InputEvent::Submit {
                    let name = input.read(cx).text().to_string();
                    this.confirm_tab_rename(&name, cx);
                }
            }),
        );
        subscriptions.push(cx.on_release(|this, _| {
            // A clean shutdown is only marked when the session actually reached
            // disk; otherwise the next start offers crash recovery instead of
            // silently losing everything since the last successful save.
            if this.save_session().is_ok() {
                this.profile.mark_clean_shutdown();
            } else {
                log::error!("final session save failed; not marking clean shutdown");
            }
        }));
        subscriptions.push(cx.observe_window_appearance(window, |this, window, cx| {
            this.system_dark = matches!(
                window.appearance(),
                gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
            );
            if matches!(this.state.settings.theme, ThemeMode::System) {
                this.apply_theme(cx);
            } else {
                cx.notify();
            }
        }));

        let initial_tab_recency = state
            .active_tab
            .into_iter()
            .chain(state.tabs.iter().map(|tab| tab.id).rev())
            .fold(Vec::new(), |mut recency, tab| {
                if !recency.contains(&tab) {
                    recency.push(tab);
                }
                recency
            });
        let engine_present = engine.is_some();
        let initial_snapshot_signature = if profile.state_read_only {
            file_signature(&profile.session_path())
        } else {
            None
        };
        let initial_readonly_baseline = if profile.state_read_only {
            Some(readonly_state_fingerprint(&state))
        } else {
            None
        };
        let mut view = Self {
            profile,
            state,
            engine,
            engine_wake,
            engine_error,
            content_unsandboxed: content_unsandboxed && engine_present,
            remote_unsafe_allowed,
            sandbox_requested,
            invalid_security_flags,
            address,
            palette_input,
            palette_selection: 0,
            palette_scroll: gpui::ScrollHandle::new(),
            find_input,
            prompt_input,
            workspace_name_input,
            tab_name_input,
            library_input,
            settings_input,
            bookmark_title_input,
            bookmark_url_input,
            bookmark_folder_input,
            web_focus: cx.focus_handle().tab_stop(true),
            frame_cache: HashMap::new(),
            favicon_cache: HashMap::new(),
            navigation_history: HashMap::new(),
            pending_history_traversal: HashMap::new(),
            pending_navigation_rollback: HashMap::new(),
            show_palette: false,
            show_menu: false,
            tab_menu: None,
            workspace_menu: None,
            workspace_editing: None,
            workspace_create_open: false,
            workspace_create_editing: None,
            workspace_create_color_index: 0,
            workspace_create_icon_index: 0,
            tab_renaming: None,
            workspace_delete_confirmation: None,
            pane_layout_menu: None,
            split_picker_open: false,
            library_query: String::new(),
            settings_query: String::new(),
            library_open_last: false,
            settings_open_last: false,
            bookmark_editing: None,
            bookmark_focus_pending: false,
            history_delete_confirmation: None,
            show_history: false,
            show_downloads: false,
            show_bookmarks: false,
            show_settings: false,
            find_visible: false,
            find_matches: None,
            find_result: Rc::new(RefCell::new(None)),
            find_generation: 0,
            find_failed: false,
            find_query_text: String::new(),
            reader_document: None,
            reader_result: Rc::new(RefCell::new(None)),
            reader_generation: 0,
            status: startup_notice.unwrap_or_default(),
            status_clear_scheduled_for: None,
            content_size: (1024, 768),
            viewport_width: 1200.0,
            viewport_height: 820.0,
            pane_sizes: HashMap::new(),
            pane_visibility: HashMap::new(),
            panes: Vec::new(),
            _glance: None,
            glance_url: None,
            glance_opener: None,
            split_selection: Vec::new(),
            permission_request: None,
            clear_confirmation: None,
            import_confirmation: None,
            download_confirmation: None,
            saveable_text_download: None,
            download_probes: HashMap::new(),
            active_download: None,
            address_query: String::new(),
            address_selection: 0,
            embedder_controls: HashMap::new(),
            next_control_id: 1,
            tab_document_generation: HashMap::new(),
            presented_control: None,
            inflight_file_picker: None,
            last_prompt_seeded: None,
            unload_dialog: None,
            pending_mouse_inputs: std::collections::VecDeque::new(),
            mouse_flush_scheduled: false,
            animating_tabs: HashSet::new(),
            animation_pump_scheduled: false,
            tab_recency: initial_tab_recency,
            suspension_checks: HashMap::new(),
            visibility_epoch: 0,
            suspension_blocked: HashSet::new(),
            suspending_tabs: HashSet::new(),
            manual_sleep: HashSet::new(),
            restore_retry_pending: HashSet::new(),
            keyboard_shift_pressed: false,
            keyboard_control_pressed: false,
            keyboard_alt_pressed: false,
            prompt_focus_pending: None,
            empty_split_focus_pending: None,
            force_sleep: HashSet::new(),
            sleep_confirmation: None,
            sleep_confirmation_scroll: None,
            state_dirty: false,
            save_failure_count: 0,
            state_save_scheduled: false,
            readonly_snapshot_signature: initial_snapshot_signature,
            readonly_snapshot_checked: None,
            readonly_local_mutations: false,
            readonly_baseline_fingerprint: initial_readonly_baseline,
            readonly_poll_scheduled: false,
            web_notifications: std::collections::VecDeque::new(),
            web_fullscreen: false,
            compact_hover: false,
            compact_hover_generation: 0,
            warning_expanded: false,
            system_dark: true,
            private,
            crash_recovery: crashed && !private,
            _subscriptions: subscriptions,
        };
        if let Some(active) = view.state.active_tab {
            let url = view
                .state
                .tab(active)
                .map(|tab| tab.url.clone())
                .unwrap_or_else(|| "about:blank".into());
            view.create_engine_tab(active, &url);
            let editor_text = if url == "about:blank" { "" } else { &url };
            view.address
                .update(cx, |input, cx| input.set_text(editor_text, cx));
            view.address_query.clear();
            if let Some(group) = view
                .state
                .split_for_tab(active)
                .map(|group| group.tabs.clone())
            {
                for tab in group {
                    if tab != active
                        && let Some(url) = view.state.tab(tab).map(|tab| tab.url.clone())
                    {
                        view.create_engine_tab(tab, &url);
                    }
                }
            }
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

    fn wake_engine(&self) {
        let _ = self.engine_wake.unbounded_send(());
    }

    /// Persists the session; the caller decides what failure means. Returns the
    /// error instead of swallowing it so dirty state is never cleared and a clean
    /// shutdown is never marked for a session that failed to reach disk.
    pub fn save_session(&self) -> Result<(), anyhow::Error> {
        self.profile.save_session(&self.state)
    }

    fn mark_state_dirty(&mut self) {
        if self.profile.state_read_only {
            self.readonly_local_mutations = true;
        }
        let was_dirty = self.state_dirty;
        self.state_dirty = true;
        if !was_dirty {
            self.wake_engine();
        }
    }

    fn schedule_state_save(&mut self, cx: &mut Context<Self>) {
        if !self.state_dirty || self.state_save_scheduled {
            return;
        }
        self.state_save_scheduled = true;
        // Exponential backoff on repeated save failures (5s, 10s, 20s, ... capped
        // at 5 minutes) so a full or unwritable disk neither loses the dirty
        // session nor spins the saver.
        let delay_secs = 5u64
            .saturating_mul(1u64 << self.save_failure_count.min(6))
            .min(300);
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(delay_secs))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.state_save_scheduled = false;
                view.save_session_if_dirty();
                if view.state_dirty {
                    view.schedule_state_save(cx);
                }
            });
        })
        .detach();
    }

    fn save_session_if_dirty(&mut self) {
        if !self.state_dirty {
            return;
        }
        match self.save_session() {
            Ok(()) => {
                self.state_dirty = false;
                self.save_failure_count = 0;
            }
            Err(error) => {
                // Dirty state is kept so the next backoff retry still writes the
                // full session; the failure is visible instead of silent.
                self.save_failure_count = (self.save_failure_count + 1).min(8);
                log::error!("session save failed: {error:#}");
                self.status =
                    format!("Session could not be saved ({error:#}); retrying automatically");
            }
        }
    }

    fn ensure_readonly_snapshot_poll(&mut self, cx: &mut Context<Self>) {
        if !self.profile.state_read_only || self.private || self.readonly_poll_scheduled {
            return;
        }
        self.readonly_poll_scheduled = true;
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(2)).await;
                if this.update(cx, |view, cx| view.pump_engine(cx)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    fn refresh_readonly_snapshot(&mut self, cx: &mut Context<Self>, force: bool) -> bool {
        if !self.profile.state_read_only || self.private {
            return false;
        }
        let now = Instant::now();
        if !force
            && self
                .readonly_snapshot_checked
                .is_some_and(|checked| now.duration_since(checked) < Duration::from_secs(2))
        {
            return false;
        }
        self.readonly_snapshot_checked = Some(now);
        let signature = file_signature(&self.profile.session_path());
        let baseline_matches = self
            .readonly_baseline_fingerprint
            .as_deref()
            .is_none_or(|baseline| baseline == readonly_state_fingerprint(&self.state));
        if !force
            && (signature.is_none()
                || signature == self.readonly_snapshot_signature
                || !baseline_matches)
        {
            return false;
        }
        let Ok(Some(mut snapshot)) = self.profile.load_session() else {
            return false;
        };
        snapshot.normalize();
        if snapshot.tabs.is_empty() {
            return false;
        }
        self.readonly_snapshot_signature = signature;
        self.readonly_local_mutations = false;
        let previous_urls: HashMap<TabId, String> = self
            .state
            .tabs
            .iter()
            .map(|tab| (tab.id, tab.url.clone()))
            .collect();
        let previous_ids: HashSet<TabId> = previous_urls.keys().copied().collect();
        let next_ids: HashSet<TabId> = snapshot.tabs.iter().map(|tab| tab.id).collect();
        let initially_live: HashSet<TabId> = snapshot
            .active_tab
            .into_iter()
            .flat_map(|active| {
                let split = snapshot
                    .split_for_tab(active)
                    .map(|group| group.tabs.clone())
                    .unwrap_or_default();
                std::iter::once(active).chain(split)
            })
            .collect();
        for tab in &mut snapshot.tabs {
            if !initially_live.contains(&tab.id) && tab.lifecycle != TabLifecycle::Crashed {
                tab.lifecycle = TabLifecycle::Suspended;
            }
        }
        for (id, old_url) in previous_urls {
            let new_url = snapshot
                .tabs
                .iter()
                .find(|tab| tab.id == id)
                .map(|tab| tab.url.as_str());
            let keep_live = initially_live.contains(&id);
            if new_url != Some(old_url.as_str()) || !keep_live {
                if let Some(engine) = &mut self.engine {
                    engine.close_tab(id);
                }
                self.frame_cache.remove(&id);
                self.favicon_cache.remove(&id);
                self.navigation_history.remove(&id);
                self.pending_history_traversal.remove(&id);
                self.pending_navigation_rollback.remove(&id);
                self.embedder_controls.remove(&id);
                if self.presented_control.is_some_and(|(_, owner)| owner == id) {
                    self.presented_control = None;
                }
            }
        }
        for id in next_ids {
            if initially_live.contains(&id)
                && (!previous_ids.contains(&id)
                    || self
                        .engine
                        .as_ref()
                        .is_some_and(|engine| engine.tab(id).is_none()))
                && let Some(url) = snapshot
                    .tabs
                    .iter()
                    .find(|tab| tab.id == id)
                    .map(|tab| tab.url.clone())
            {
                self.create_engine_tab(id, &url);
            }
        }
        self.state = snapshot;
        self.readonly_baseline_fingerprint = Some(readonly_state_fingerprint(&self.state));
        if let Some(engine) = &self.engine {
            for tab in &self.state.tabs {
                engine.set_focused(tab.id, self.state.active_tab == Some(tab.id));
            }
        }
        let active_text = self
            .state
            .active_tab
            .and_then(|id| self.state.tab(id))
            .map(|tab| {
                if tab.url == "about:blank" {
                    String::new()
                } else {
                    tab.url.clone()
                }
            })
            .unwrap_or_default();
        self.address
            .update(cx, |input, cx| input.set_text(active_text, cx));
        self.status = "Synchronized read-only snapshot from primary window".into();
        cx.notify();
        true
    }

    fn queue_mouse_input(&mut self, tab: TabId, event: servo::InputEvent) {
        let was_empty = self.pending_mouse_inputs.is_empty();
        push_bounded_mouse_input(&mut self.pending_mouse_inputs, tab, event);
        if was_empty {
            self.wake_engine();
        }
    }

    fn queue_mouse_input_and_flush(
        &mut self,
        tab: TabId,
        event: servo::InputEvent,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        self.queue_mouse_input(tab, event);
        if self.mouse_flush_scheduled {
            return;
        }
        self.mouse_flush_scheduled = true;
        cx.defer_in(window, |this, _, cx| {
            this.mouse_flush_scheduled = false;
            this.pump_engine(cx);
        });
    }

    fn drain_coalesced_mouse_inputs(&mut self) -> Vec<(TabId, servo::InputEvent)> {
        drain_coalesced_mouse_inputs(&mut self.pending_mouse_inputs)
    }

    fn schedule_animation_pump(&mut self, cx: &mut Context<Self>) {
        if self.animation_pump_scheduled {
            return;
        }
        self.animation_pump_scheduled = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(10))
                .await;
            let _ = this.update(cx, |view, cx| {
                view.animation_pump_scheduled = false;
                if !view.animating_tabs.is_empty() || !view.suspension_checks.is_empty() {
                    view.pump_engine(cx);
                }
            });
        })
        .detach();
    }

    fn pump_engine(&mut self, cx: &mut Context<Self>) {
        self.schedule_state_save(cx);
        for (tab, input) in self.drain_coalesced_mouse_inputs() {
            let select_opening_click_release = matches!(
                &input,
                servo::InputEvent::MouseButton(event)
                    if event.action == servo::MouseButtonAction::Up
                        && event.button == servo::MouseButton::Primary
            ) && self
                .embedder_controls
                .get(&tab)
                .and_then(|controls| controls.first())
                .is_some_and(|owned| {
                    matches!(owned.control, servo::EmbedderControl::SelectElement(_))
                });
            if !select_opening_click_release && let Some(engine) = &self.engine {
                engine.input(tab, input);
            }
        }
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
            && let Some((tab, feature, origin, request)) = shared.take_permission_request()
        {
            let current_origin = self
                .state
                .tab(tab)
                .and_then(|tab| normalized_origin(&tab.url));
            if self.state.tab(tab).is_none()
                || origin.is_empty()
                || current_origin.as_deref() != Some(origin.as_str())
            {
                // Same staleness fencing as the manual response path: a cached
                // decision must never auto-allow a request whose document navigated
                // or whose tab closed before the pump picked it up.
                request.deny();
                self.status = "Denied stale or unknown-origin permission request".into();
                changed = true;
            } else {
                match self.state.permission_decision(&origin, &feature) {
                    PermissionDecision::Allow => request.allow(),
                    PermissionDecision::Deny => request.deny(),
                    PermissionDecision::Ask => {
                        self.permission_request = Some((tab, feature, origin, request));
                        changed = true;
                    }
                }
            }
        }
        if let Some((tab, request)) = shared.take_unload_request() {
            // Consent to destroy page state is scoped to a single close attempt:
            // it applies only while the suspension close that the user confirmed
            // is actually in flight. A leftover entry must never auto-allow an
            // unrelated future beforeunload on the same tab id after a restore,
            // navigation or reactivation — it is dropped and the request takes
            // the normal interactive path.
            let close_in_flight = self.suspending_tabs.contains(&tab);
            let outcome = unload_request_outcome(self.force_sleep.contains(&tab), close_in_flight);
            if !close_in_flight {
                self.force_sleep.remove(&tab);
            }
            if outcome == UnloadOutcome::AllowConfirmedClose {
                self.force_sleep.remove(&tab);
                self.suspending_tabs.remove(&tab);
                // The user explicitly confirmed the state loss for this manual
                // sleep; allowing the unload is their leave decision, not an
                // automatic one.
                request.allow();
                changed = true;
            } else if outcome == UnloadOutcome::DenyHibernationClose
                && self.suspending_tabs.remove(&tab)
            {
                // A tab being hibernated answered close with beforeunload. The close
                // is cancelled, the tab stays fully live and is excluded from future
                // automatic suspension — page state is never silently discarded.
                request.deny();
                self.suspension_blocked.insert(tab);
                if let Some(item) = self.state.tab_mut(tab)
                    && item.lifecycle == TabLifecycle::Suspended
                {
                    item.lifecycle = TabLifecycle::Background;
                }
                self.state.scroll_offsets.remove(&tab);
                self.status =
                    "Tab kept awake: the page asked before unloading, so it stays loaded".into();
                self.mark_state_dirty();
                changed = true;
            } else if self.state.tab(tab).is_none() {
                request.allow();
            } else if self.unload_dialog.is_none() {
                self.unload_dialog = Some((tab, request));
                changed = true;
            } else {
                // Another unload dialog is being presented: the request goes back
                // to the queue instead of being dropped unanswered.
                if let Some(engine) = &self.engine {
                    engine.shared().requeue_unload_request(tab, request);
                }
            }
        }
        for (tab, control) in shared.drain_controls() {
            match control {
                servo::EmbedderControl::InputMethod(_) => {}
                servo::EmbedderControl::Tooltip(tooltip) => {
                    self.status = tooltip.text;
                }
                control => {
                    let generation = self.tab_document_generation.get(&tab).copied().unwrap_or(0);
                    let owned = OwnedControl {
                        id: self.next_control_id,
                        generation,
                        control,
                    };
                    self.next_control_id += 1;
                    let queue = self.embedder_controls.entry(tab).or_default();
                    if queue.len() >= MAX_QUEUED_CONTROLS_PER_TAB {
                        // Bounded queue: dropping the control releases Servo's automatic
                        // default response instead of leaking unbounded pending dialogs.
                        self.status =
                            "Dismissed excess web dialog; page opened too many at once".into();
                        drop(owned);
                    } else {
                        queue.push(owned);
                    }
                    changed = true;
                }
            }
        }
        if let Some((generation, tab, matches)) = self.find_result.borrow_mut().take() {
            // Generation fencing: a late response from an older query, a previous tab
            // or before a navigation is discarded instead of overwriting fresh state.
            if find_response_applies(generation, self.find_generation, tab, self.state.active_tab) {
                if matches == usize::MAX {
                    self.find_matches = None;
                    self.find_failed = true;
                } else {
                    self.find_matches = Some(matches);
                    self.find_failed = false;
                }
                changed = true;
            }
        }
        if self.reader_document.as_ref().is_some_and(|document| {
            self.state.active_tab != Some(document.tab)
                || self
                    .state
                    .tab(document.tab)
                    .is_none_or(|tab| tab.url != document.url)
        }) {
            self.reader_document = None;
            changed = true;
        }
        if let Some((generation, tab, url, result)) = self.reader_result.borrow_mut().take()
            && generation == self.reader_generation
            && self.state.active_tab == Some(tab)
            && self.state.tab(tab).is_some_and(|active| active.url == url)
        {
            match result {
                Ok(payload) => match serde_json::from_str::<serde_json::Value>(&payload) {
                    Ok(value) if value.get("ok").and_then(|item| item.as_bool()) == Some(true) => {
                        let text = value
                            .get("text")
                            .and_then(|item| item.as_str())
                            .unwrap_or_default()
                            .to_string();
                        if text.trim().len() >= 80 {
                            self.reader_document = Some(ReaderDocument {
                                tab,
                                url,
                                title: value
                                    .get("title")
                                    .and_then(|item| item.as_str())
                                    .filter(|title| !title.trim().is_empty())
                                    .unwrap_or("Reader")
                                    .to_string(),
                                text,
                                truncated: value
                                    .get("truncated")
                                    .and_then(|item| item.as_bool())
                                    .unwrap_or(false),
                            });
                            self.status.clear();
                        } else {
                            self.status =
                                "Reader mode needs a readable local article or text page".into();
                        }
                    }
                    Ok(value) => {
                        self.status = value
                            .get("error")
                            .and_then(|item| item.as_str())
                            .unwrap_or("This page does not expose readable article text")
                            .to_string();
                    }
                    Err(_) => {
                        self.status = "Reader extraction returned invalid data".into();
                    }
                },
                Err(error) => {
                    self.status = format!("Reader extraction failed: {error}");
                }
            }
            changed = true;
        }
        for (tab, frame) in shared.drain_dirty_frames() {
            let old = self.frame_cache.get(&tab).map(|image| image.id);
            let render = render_image(frame);
            if old != Some(render.id) {
                self.frame_cache.insert(tab, render);
                changed = true;
            }
        }
        if self.process_download_probes() {
            changed = true;
        }
        if self.process_active_download() {
            changed = true;
        }
        if self.refresh_readonly_snapshot(cx, false) {
            changed = true;
        }
        self.process_suspension_checks();
        self.enforce_hibernation_policy();
        if !self.animating_tabs.is_empty() || !self.suspension_checks.is_empty() {
            self.schedule_animation_pump(cx);
        }
        if changed {
            cx.notify();
        }
    }

    fn handle_engine_event(&mut self, event: EngineEvent, cx: &mut Context<Self>) {
        match event {
            EngineEvent::UrlChanged { tab, url } => {
                let traversal = self
                    .pending_history_traversal
                    .remove(&tab)
                    .is_some_and(|expected| expected == url);
                self.pending_navigation_rollback.remove(&tab);
                record_navigation_history(&mut self.navigation_history, tab, &url, traversal);
                self.force_sleep.remove(&tab);
                self.restore_retry_pending.remove(&tab);
                // New document commits invalidate every control queued by the previous
                // document: dropping them releases Servo's automatic default response.
                *self.tab_document_generation.entry(tab).or_insert(0) += 1;
                if let Some(controls) = self.embedder_controls.get_mut(&tab)
                    && !controls.is_empty()
                {
                    controls.clear();
                    self.status = "Dismissed web dialogs invalidated by navigation".into();
                }
                if self
                    .presented_control
                    .is_some_and(|(_, owner)| owner == tab)
                {
                    self.presented_control = None;
                }
                if self
                    .inflight_file_picker
                    .is_some_and(|(_, owner, _)| owner == tab)
                {
                    self.inflight_file_picker = None;
                }
                if self._glance == Some(tab) {
                    // Track redirects inside the ephemeral view so promote/split use
                    // the actual final URL rather than the captured request URL.
                    self.glance_url = Some(url.clone());
                } else if self.glance_opener == Some(tab) && self._glance.is_some() {
                    // The opener navigated away: the preview loses its context.
                    self.close_glance();
                }
                self.suspension_checks.remove(&tab);
                self.suspension_blocked.remove(&tab);
                let private = history_is_private(&self.state, tab, self.private);
                if let Some(item) = self.state.tab_mut(tab) {
                    item.url = url.clone();
                }
                self.deny_stale_permission_for_tab(tab, Some(&url));
                if self
                    .saveable_text_download
                    .as_ref()
                    .is_some_and(|request| request.tab == tab)
                {
                    self.saveable_text_download = None;
                }
                if self.state.active_tab == Some(tab) {
                    let editor_text = if url == "about:blank" {
                        ""
                    } else {
                        url.as_str()
                    };
                    self.address
                        .update(cx, |input, cx| input.set_text(editor_text, cx));
                    self.address_query.clear();
                }
                // A scroll offset belongs to the exact document it was captured
                // from: once the tab navigates anywhere else the entry is dropped
                // instead of leaking or restoring into the wrong page.
                if self
                    .state
                    .scroll_offsets
                    .get(&tab)
                    .is_some_and(|(_, _, stored)| *stored != url)
                {
                    self.state.scroll_offsets.remove(&tab);
                }
                if !matches!(url.as_str(), "about:blank" | "about:srcdoc") {
                    let now = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map_or(0, |time| time.as_secs() as i64);
                    self.state.add_history(url, "", now, private);
                }
                self.mark_state_dirty();
            }
            EngineEvent::TitleChanged { tab, title } => {
                let mut history_update = None;
                if let Some(item) = self.state.tab_mut(tab)
                    && let Some(title) = title.filter(|title| !title.trim().is_empty())
                {
                    item.title = title.clone();
                    history_update = Some((item.url.clone(), title));
                }
                if let Some((url, title)) = history_update {
                    self.state.update_history_title(&url, &title);
                }
                self.mark_state_dirty();
            }
            EngineEvent::LoadChanged { tab, status } => {
                if matches!(
                    status,
                    EngineLoadStatus::Started | EngineLoadStatus::HeadParsed
                ) {
                    self.suspension_checks.remove(&tab);
                }
                let mut restore_scroll = None;
                let mut restore_finished = false;
                let mut restore_stopped = false;
                if let Some(item) = self.state.tab_mut(tab) {
                    // Stopped is not a successful reload: the restore was interrupted
                    // before completion, so the stored scroll position must survive
                    // for an explicit retry instead of being silently dropped.
                    item.load = Some(match status {
                        EngineLoadStatus::Started | EngineLoadStatus::HeadParsed => {
                            LoadState::Loading
                        }
                        EngineLoadStatus::Complete => LoadState::Complete,
                        EngineLoadStatus::Stopped => LoadState::Stopped,
                    });
                    // Note: load events must NOT reset the Crashed lifecycle here:
                    // Servo's automatic replacement crash pipeline itself loads a
                    // crash page and would immediately erase the crashed state,
                    // leaving nothing for the explicit reload-recovery to repair.
                    // The Crashed lifecycle is left only through the explicit
                    // close+recreate recovery path.
                    restore_finished = matches!(status, EngineLoadStatus::Complete)
                        && item.lifecycle == TabLifecycle::Restoring;
                    restore_stopped = matches!(status, EngineLoadStatus::Stopped)
                        && item.lifecycle == TabLifecycle::Restoring;
                }
                if matches!(status, EngineLoadStatus::Stopped)
                    && let Some(previous_url) = self.pending_navigation_rollback.remove(&tab)
                {
                    if let Some(item) = self.state.tab_mut(tab) {
                        item.url = previous_url.clone();
                    }
                    if self.state.active_tab == Some(tab) {
                        let editor_text = if previous_url == "about:blank" {
                            ""
                        } else {
                            previous_url.as_str()
                        };
                        self.address
                            .update(cx, |input, cx| input.set_text(editor_text, cx));
                        self.address_query.clear();
                    }
                }
                if restore_stopped {
                    if let Some(item) = self.state.tab_mut(tab) {
                        item.lifecycle = TabLifecycle::Loaded;
                    }
                    self.restore_retry_pending.insert(tab);
                    self.status =
                        "Sleeping tab reload was interrupted; scroll position kept, reload to retry"
                            .into();
                    self.benchmark_event("restore_interrupted");
                }
                // Retry after an interrupted restore: the first successful load
                // completion that is not itself a restore consumes the preserved
                // scroll offset exactly once, and only for the exact URL it was
                // captured from (the UrlChanged purge already dropped mismatches).
                if matches!(status, EngineLoadStatus::Complete)
                    && !restore_finished
                    && self.restore_retry_pending.remove(&tab)
                {
                    let current_url = self.state.tab(tab).map(|item| item.url.clone());
                    let offset = scroll_offset_for_url(
                        self.state.scroll_offsets.get(&tab),
                        current_url.as_deref(),
                    );
                    if offset.is_some() {
                        self.state.scroll_offsets.remove(&tab);
                        restore_scroll = offset;
                    }
                }
                if restore_finished {
                    let current_url = self.state.tab(tab).map(|item| item.url.clone());
                    if let Some(item) = self.state.tab_mut(tab) {
                        item.lifecycle = TabLifecycle::Loaded;
                    }
                    self.status = "Sleeping tab reloaded; page state was not preserved".into();
                    self.benchmark_event("restore_complete");
                    // The stored URL is part of the scroll key: an offset only applies
                    // to the exact document it was captured from, never to a later
                    // navigation target.
                    let offset = scroll_offset_for_url(
                        self.state.scroll_offsets.get(&tab),
                        current_url.as_deref(),
                    );
                    if offset.is_some() {
                        self.state.scroll_offsets.remove(&tab);
                    }
                    restore_scroll = offset;
                    self.restore_retry_pending.remove(&tab);
                }
                if let Some((x, y)) = restore_scroll
                    && let Some(engine) = &self.engine
                {
                    let script = format!("window.scrollTo({x}, {y})");
                    engine.evaluate(tab, script, |_| {});
                    self.wake_engine();
                }
                if matches!(status, EngineLoadStatus::Complete) {
                    if self.state.tab(tab).is_some_and(|item| item.muted)
                        && let Some(engine) = &self.engine
                    {
                        engine.evaluate(
                            tab,
                            "document.querySelectorAll('audio,video').forEach(media => media.muted = true); 'ok'",
                            |_| {},
                        );
                        self.wake_engine();
                    }
                    self.start_download_probe(tab);
                }
                self.mark_state_dirty();
            }
            EngineEvent::Crashed { tab, reason } => {
                log::warn!("tab {tab:?} crashed: {reason}");
                if let Some(item) = self.state.tab_mut(tab) {
                    item.load = Some(LoadState::Crashed(reason.clone()));
                    item.lifecycle = TabLifecycle::Crashed;
                }
                self.status = format!("Tab crashed: {reason}");
                self.mark_state_dirty();
            }
            EngineEvent::Closed { tab } => {
                self.close_tab(tab, cx);
            }
            EngineEvent::NewViewCreated { parent, tab } => {
                let private = inherited_private(&self.state, parent, self.private);
                self.state.new_tab("about:blank", private);
                if let Some(last) = self.state.tabs.last_mut() {
                    last.id = tab;
                }
                self.state.active_tab = Some(tab);
                self.mark_state_dirty();
            }
            EngineEvent::GlanceRequested { tab, url } => {
                // A new request replaces any existing glance; the old ephemeral engine
                // tab is closed first so repeat/late requests cannot orphan it.
                self.close_glance();
                let glance = TabId::new();
                if let Some(engine) = &mut self.engine {
                    match engine.create_tab(glance, &url, dpi::PhysicalSize::new(900, 620), 1.0) {
                        Ok(()) => {
                            self._glance = Some(glance);
                            self.glance_url = Some(url.clone());
                            self.glance_opener = Some(tab);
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
                    controls.retain(|item| item.control.id() != control);
                }
            }
            EngineEvent::PermissionRequested { .. } => {}
            EngineEvent::UnloadRequested { .. } => {}
            EngineEvent::EmbedderControlShown { .. } => {}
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
            EngineEvent::FaviconChanged {
                tab,
                width,
                height,
                rgba,
            } => {
                if valid_favicon_rgba(width, height, rgba.len())
                    && let Some(image) =
                        image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(width, height, rgba)
                {
                    self.favicon_cache.insert(
                        tab,
                        Arc::new(RenderImage::new(SmallVec::from_elem(Frame::new(image), 1))),
                    );
                }
            }
            EngineEvent::HistoryChanged {
                tab,
                entries,
                current,
            } => {
                // Servo's delegate callback is useful as an initial seed, but it
                // is not reliable enough to be the source of truth after the
                // browser's own traversal fallback starts issuing explicit loads.
                self.navigation_history
                    .entry(tab)
                    .or_insert((entries, current));
            }
            EngineEvent::AnimatingChanged { tab, animating } => {
                if animating {
                    self.animating_tabs.insert(tab);
                } else {
                    self.animating_tabs.remove(&tab);
                }
            }
            EngineEvent::ResourceBlocked {
                tab,
                url,
                main_frame,
            } => {
                // Subresource blocks must not clobber an otherwise loadable page;
                // a main-frame block means the document itself never ran.
                if main_frame && let Some(tab_state) = self.state.tab_mut(tab) {
                    tab_state.load = Some(LoadState::Failed(format!(
                        "Blocked remote load of {url}: web content is not sandboxed on this platform. Only loopback/local pages load by default. Never enter real passwords or payment data."
                    )));
                    self.mark_state_dirty();
                }
                cx.notify();
            }
            EngineEvent::NavigationBlocked { tab, url } => {
                self.pending_history_traversal.remove(&tab);
                // Fail-closed posture: the engine denied this navigation because content
                // is unsandboxed and no deliberate opt-in was given. Surface a native
                // error page; the page never started loading, so nothing remote ran.
                if let Some(tab_state) = self.state.tab_mut(tab) {
                    tab_state.load = Some(LoadState::Failed(format!(
                        "Blocked remote navigation to {url}: web content is not sandboxed on this platform (Servo Linux sandbox is unavailable). Only loopback/local pages load by default. For deliberate testing, restart with ZEN_UNSAFE_ALLOW_REMOTE=1. Never enter real passwords or payment data."
                    )));
                }
                self.status = format!("Blocked unsafe remote navigation to {url}");
                self.mark_state_dirty();
            }
            EngineEvent::ConsoleMessage { .. }
            | EngineEvent::FrameReady { .. }
            | EngineEvent::NavigationRequested { .. }
            | EngineEvent::NewViewRequested { .. } => {}
        }
    }

    fn benchmark_event(&self, event: &str) {
        let Ok(path) = std::env::var("ZEN_BENCHMARK_EVENTS") else {
            return;
        };
        let Ok(ms) = SystemTime::now().duration_since(UNIX_EPOCH) else {
            return;
        };
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            use std::io::Write as _;
            let _ = writeln!(file, "{{\"event\":\"{event}\",\"ms\":{}}}", ms.as_millis());
        }
    }

    fn touch_tab_recency(&mut self, id: TabId) {
        self.tab_recency.retain(|tab| *tab != id);
        self.tab_recency.insert(0, id);
    }

    fn visible_tabs(&self) -> HashSet<TabId> {
        let mut visible: HashSet<TabId> = self.panes.iter().map(|pane| pane.tab).collect();
        if let Some(active) = self.state.active_tab {
            visible.insert(active);
        }
        visible
    }

    /// One eligibility predicate for every embedder-side condition that makes
    /// closing a tab destructive: live modal dialogs (alert/confirm/prompt), a
    /// presented native control, an in-flight native file picker, a pending
    /// permission request, a beforeunload dialog, a Glance preview or its opener.
    /// Used both when candidacy is computed and re-evaluated immediately before
    /// the engine tab is closed, because any of these can appear while the
    /// in-page safety check is running.
    fn tab_has_active_interaction(&self, id: TabId) -> bool {
        self.embedder_controls
            .get(&id)
            .is_some_and(|controls| !controls.is_empty())
            || self.presented_control.is_some_and(|(_, owner)| owner == id)
            || self
                .inflight_file_picker
                .is_some_and(|(_, owner, _)| owner == id)
            || self
                .permission_request
                .as_ref()
                .is_some_and(|(tab, ..)| *tab == id)
            || self
                .unload_dialog
                .as_ref()
                .is_some_and(|(tab, _)| *tab == id)
            || self.glance_opener == Some(id)
            || self._glance == Some(id)
    }

    fn can_suspend_tab(&self, id: TabId) -> bool {
        let visible = self.visible_tabs();
        self.state.tab(id).is_some()
            && self
                .engine
                .as_ref()
                .is_some_and(|engine| engine.tab(id).is_some())
            && !visible.contains(&id)
            && !self.suspension_blocked.contains(&id)
            && !self.suspension_checks.contains_key(&id)
            && !self.tab_has_active_interaction(id)
            && self.state.tab(id).is_some_and(|tab| {
                !tab.pinned
                    && !tab.essential
                    && tab.lifecycle != TabLifecycle::Suspended
                    && tab.lifecycle != TabLifecycle::Restoring
                    && tab.lifecycle != TabLifecycle::Crashed
                    && !matches!(tab.load, Some(LoadState::Loading))
                    && !matches!(tab.load, Some(LoadState::Crashed(_)))
            })
    }

    /// Manual sleep is always available regardless of the auto-hibernation
    /// opt-in: it runs the same safety probe and either suspends cleanly or
    /// asks the user to confirm the state loss explicitly.
    fn manual_sleep_tab(&mut self, id: TabId) {
        let missing_state = self.state.tab(id).is_none();
        let missing_engine = !self
            .engine
            .as_ref()
            .is_some_and(|engine| engine.tab(id).is_some());
        let visible = self.visible_tabs().contains(&id);
        let busy = self.tab_has_active_interaction(id);
        if missing_state || missing_engine || visible || busy {
            log::info!(
                "manual sleep refused for {id:?}: state={missing_state} engine={missing_engine} visible={visible} busy={busy}"
            );
            self.status = "This tab cannot sleep right now".into();
            return;
        }
        log::info!("manual sleep requested for {id:?}");
        self.manual_sleep.insert(id);
        self.start_suspension_check(id);
        if !self.suspension_checks.contains_key(&id) {
            // The probe could not even start (no engine round trip): ask directly.
            self.manual_sleep.remove(&id);
            self.sleep_confirmation = Some(id);
        }
    }

    fn start_suspension_check(&mut self, id: TabId) {
        let manual = self.manual_sleep.contains(&id);
        if (!manual && !auto_hibernation_enabled(self.state.settings.hibernate_inactive_tabs))
            || !self.can_suspend_tab(id)
        {
            return;
        }
        let url = self
            .state
            .tab(id)
            .map(|tab| tab.url.clone())
            .unwrap_or_default();
        let epoch = self.visibility_epoch;
        let cell: SuspensionCheckCell = Rc::new(RefCell::new(None));
        let callback_cell = cell.clone();
        log::info!("starting suspension probe for {id:?}");
        let started = self.engine.as_ref().is_some_and(|engine| {
            engine.evaluate(id, SUSPENSION_SAFETY_SCRIPT, move |result| {
                let result = result
                    .map_err(|error| format!("{error:?}"))
                    .and_then(|value| match value {
                        servo::JSValue::String(report) => Ok(report),
                        other => Err(format!("unexpected suspension check result {other:?}")),
                    });
                *callback_cell.borrow_mut() = Some(result);
            })
        });
        if started {
            log::debug!("starting tab suspension safety check for {id:?}");
            self.suspension_checks
                .insert(id, (cell, epoch, url, std::time::Instant::now()));
            self.wake_engine();
        } else {
            self.suspension_blocked.insert(id);
        }
    }

    fn complete_suspension(&mut self, id: TabId, scroll_x: f64, scroll_y: f64) {
        let manual = self.manual_sleep.remove(&id);
        if !manual
            && (!auto_hibernation_enabled(self.state.settings.hibernate_inactive_tabs)
                || !self.can_suspend_tab(id))
        {
            return;
        }
        // Revalidate immediately before the destructive close for manual sleeps
        // too: a modal, picker, permission prompt or Glance can appear while the
        // probe is in flight, and the probe verdict is already stale by then. An
        // explicit force-confirm still wins because the user just acknowledged
        // the state loss for this exact tab.
        if manual && !self.force_sleep.contains(&id) && self.tab_has_active_interaction(id) {
            self.suspension_blocked.insert(id);
            self.status = "Tab kept awake: it opened a dialog or picker while being checked".into();
            return;
        }
        if manual
            && (self.state.tab(id).is_none()
                || !self
                    .engine
                    .as_ref()
                    .is_some_and(|engine| engine.tab(id).is_some()))
        {
            return;
        }
        if let Some(engine) = &mut self.engine {
            engine.close_tab(id);
        }
        self.frame_cache.remove(&id);
        self.navigation_history.remove(&id);
        self.pending_history_traversal.remove(&id);
        self.pending_navigation_rollback.remove(&id);
        self.pane_sizes.remove(&id);
        self.pane_visibility.remove(&id);
        self.embedder_controls.remove(&id);
        if self.presented_control.is_some_and(|(_, owner)| owner == id) {
            self.presented_control = None;
        }
        if self
            .inflight_file_picker
            .is_some_and(|(_, owner, _)| owner == id)
        {
            self.inflight_file_picker = None;
        }
        if let Some((unload_tab, _)) = &self.unload_dialog
            && *unload_tab == id
        {
            // Unreachable through the eligibility predicate (a pending beforeunload
            // dialog blocks suspension), kept as defense-in-depth: a hibernating
            // close must never silently discard page state, so the unload is denied
            // and the tab stays live instead of being auto-allowed.
            if let Some((_, request)) = self.unload_dialog.take() {
                request.deny();
            }
            self.suspension_blocked.insert(id);
            return;
        }
        // If the page registers beforeunload, Servo turns this close into an
        // UnloadRequested round trip. The marker lets the event handler deny it
        // and keep the tab live instead of showing a dialog for a background
        // hibernation or auto-allowing state loss.
        self.suspending_tabs.insert(id);
        self.pending_mouse_inputs.retain(|(tab, _)| *tab != id);
        self.animating_tabs.remove(&id);
        let suspend_url = self
            .state
            .tab(id)
            .map(|tab| tab.url.clone())
            .unwrap_or_default();
        self.state
            .scroll_offsets
            .insert(id, (scroll_x, scroll_y, suspend_url));
        if let Some(tab) = self.state.tab_mut(id) {
            tab.lifecycle = TabLifecycle::Suspended;
        }
        log::debug!("suspended inactive tab {id:?}");
        self.status = "Inactive tab asleep; selecting it reloads the page".into();
        self.mark_state_dirty();
    }

    fn process_suspension_checks(&mut self) {
        let enabled = auto_hibernation_enabled(self.state.settings.hibernate_inactive_tabs);
        if !enabled {
            // The opt-in was turned off after checks started: in-flight results for
            // automatic hibernation are stale and must never close a tab. Manual
            // sleep requests are independent of the opt-in, so they survive.
            self.suspension_checks
                .retain(|tab, _| self.manual_sleep.contains(tab));
        }
        let epoch = self.visibility_epoch;
        // Bounded expiry: a page that never answers the safety probe (hung script
        // thread, killed process) must not leave the entry pending forever. The tab
        // is kept awake with a blocked reason — never force-discarded.
        let now = std::time::Instant::now();
        let expired: Vec<TabId> = self
            .suspension_checks
            .iter()
            .filter_map(|(tab, (_, _, _, started))| {
                (now.duration_since(*started) > SUSPENSION_CHECK_TIMEOUT).then_some(*tab)
            })
            .collect();
        for tab in expired {
            log::debug!("suspension check for {tab:?} timed out; tab kept awake");
            self.suspension_checks.remove(&tab);
            // The attempt is over: any consent recorded for it must not leak into
            // a later unrelated suspension or unload of the same tab.
            self.manual_sleep.remove(&tab);
            self.force_sleep.remove(&tab);
            self.suspension_blocked.insert(tab);
            self.status = "Tab kept awake: suspension safety check did not answer in time".into();
        }
        let finished: Vec<(TabId, u64, String, Result<String, String>)> = self
            .suspension_checks
            .iter()
            .filter_map(|(tab, (cell, check_epoch, url, _))| {
                cell.borrow_mut()
                    .take()
                    .map(|result| (*tab, *check_epoch, url.clone(), result))
            })
            .collect();
        for (tab, check_epoch, check_url, result) in finished {
            self.suspension_checks.remove(&tab);
            let stale = suspension_check_is_stale(
                true,
                epoch,
                check_epoch,
                self.state.tab(tab).map(|tab| tab.url.as_str()),
                &check_url,
            );
            if stale {
                // The tab was activated/shown in a split or navigated while the check
                // was in flight; the result no longer describes current page state.
                log::debug!("discarding stale suspension check for {tab:?}");
                self.manual_sleep.remove(&tab);
                self.force_sleep.remove(&tab);
                continue;
            }
            let report = match result {
                Ok(report) => report,
                Err(_) => {
                    if self.manual_sleep.remove(&tab) {
                        self.sleep_confirmation = Some(tab);
                    } else {
                        self.suspension_blocked.insert(tab);
                    }
                    continue;
                }
            };
            let mut parts = report.split('|');
            let verdict = parts.next().unwrap_or("error");
            let scroll_x = parts
                .next()
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            let scroll_y = parts
                .next()
                .and_then(|value| value.parse::<f64>().ok())
                .unwrap_or(0.0);
            if verdict == "safe" {
                self.complete_suspension(tab, scroll_x, scroll_y);
            } else if self.manual_sleep.contains(&tab) {
                // Manual sleep with a blocked probe: never silent — the user
                // explicitly confirms the state loss or the tab stays awake.
                log::debug!("manual sleep for {tab:?} needs confirmation: {verdict}");
                self.manual_sleep.remove(&tab);
                self.sleep_confirmation = Some(tab);
                self.sleep_confirmation_scroll = Some((scroll_x, scroll_y));
            } else {
                log::debug!("tab suspension blocked for {tab:?}: {verdict}");
                self.suspension_blocked.insert(tab);
            }
        }
    }

    fn enforce_hibernation_policy(&mut self) {
        if self.engine.is_none() {
            return;
        }
        let hibernation_opted_in =
            auto_hibernation_enabled(self.state.settings.hibernate_inactive_tabs);
        if !hibernation_opted_in && !self.suspension_checks.is_empty() {
            // Opt-in turned off mid-check: discard automatic checks in flight;
            // manual sleep requests are independent of the opt-in and survive.
            self.suspension_checks
                .retain(|tab, _| self.manual_sleep.contains(tab));
        }
        self.tab_recency
            .retain(|tab| self.state.tab(*tab).is_some());
        for tab in self.state.tabs.iter().rev() {
            if !self.tab_recency.contains(&tab.id) {
                self.tab_recency.push(tab.id);
            }
        }

        let visible = self.visible_tabs();
        let mut live = HashSet::new();
        let mut excluded = HashSet::new();
        if let Some(engine) = &self.engine {
            for tab in &self.state.tabs {
                if engine.tab(tab.id).is_some() {
                    live.insert(tab.id);
                }
                if tab.pinned
                    || tab.essential
                    || matches!(tab.load, Some(LoadState::Loading))
                    || matches!(
                        tab.lifecycle,
                        TabLifecycle::Restoring | TabLifecycle::Crashed
                    )
                    || self.suspension_blocked.contains(&tab.id)
                    || self.suspension_checks.contains_key(&tab.id)
                {
                    excluded.insert(tab.id);
                }
            }
        }

        let candidates = if hibernation_opted_in {
            choose_hibernation_candidates(
                &self.tab_recency,
                &live,
                &visible,
                &excluded,
                max_live_background_tabs(),
            )
        } else {
            Vec::new()
        };
        let mut lifecycle_updates = Vec::new();
        for tab in &self.state.tabs {
            let next = if visible.contains(&tab.id) {
                match tab.lifecycle {
                    TabLifecycle::Background => Some((tab.id, TabLifecycle::Loaded)),
                    _ => None,
                }
            } else if live.contains(&tab.id) && tab.lifecycle == TabLifecycle::Loaded {
                Some((tab.id, TabLifecycle::Background))
            } else {
                None
            };
            lifecycle_updates.extend(next);
        }
        for (id, lifecycle) in lifecycle_updates {
            if let Some(tab) = self.state.tab_mut(id) {
                tab.lifecycle = lifecycle;
            }
        }
        let candidates: Vec<_> = candidates.into_iter().take(4).collect();
        if !candidates.is_empty() {
            log::debug!("tab hibernation candidates {candidates:?}");
        }
        for candidate in candidates {
            self.start_suspension_check(candidate);
        }
    }

    fn create_engine_tab(&mut self, id: TabId, url: &str) {
        let was_suspended = self
            .state
            .tab(id)
            .is_some_and(|tab| tab.lifecycle == TabLifecycle::Suspended);
        let (width, height) = self.content_size;
        let mut created = false;
        if let Some(engine) = &mut self.engine
            && engine.tab(id).is_none()
        {
            match engine.create_tab(
                id,
                url,
                dpi::PhysicalSize::new(width.max(1), height.max(1)),
                1.0,
            ) {
                Ok(()) => created = true,
                Err(error) => {
                    log::error!("creating engine tab failed: {error:#}");
                    self.status = "Could not create web view".into();
                }
            }
        }
        if created {
            let zoom = self.state.tab(id).map_or(1.0, |tab| tab.zoom);
            if (zoom - 1.0).abs() > f32::EPSILON
                && let Some(engine) = &self.engine
            {
                engine.zoom(id, zoom);
            }
        }
        if created && was_suspended {
            if let Some(tab) = self.state.tab_mut(id) {
                tab.lifecycle = TabLifecycle::Restoring;
            }
            self.status =
                "Restoring sleeping tab by reloading it; page state was not preserved".into();
            self.mark_state_dirty();
        }
        self.wake_engine();
    }

    fn navigate_active(&mut self, input: &str, cx: &mut Context<Self>) {
        self.invalidate_find();
        self.reader_document = None;
        let url = normalize_url_or_search(input, &self.state.settings.search_engine);
        if let Some(active) = self.state.active_tab {
            let previous_url = self.state.tab(active).map(|tab| tab.url.clone());
            let mut issued = false;
            if self
                .engine
                .as_ref()
                .is_some_and(|engine| engine.tab(active).is_some())
            {
                if let Some(engine) = &self.engine {
                    match engine.navigate(active, &url) {
                        Ok(()) => {
                            self.wake_engine();
                            issued = true;
                        }
                        Err(error) => {
                            self.status = format!("Navigation failed: {error:#}");
                        }
                    }
                }
            } else {
                self.create_engine_tab(active, &url);
                issued = true;
            }
            if issued {
                if let Some(previous_url) = previous_url.filter(|previous| *previous != url) {
                    self.pending_navigation_rollback
                        .entry(active)
                        .or_insert(previous_url);
                }
                if let Some(tab) = self.state.tab_mut(active) {
                    tab.url = url.clone();
                    tab.load = Some(LoadState::Loading);
                    self.mark_state_dirty();
                }
            }
        }
        cx.notify();
    }

    fn new_tab(&mut self, url: &str, private: bool, cx: &mut Context<Self>) -> TabId {
        let id = self.state.new_tab(url, private || self.private);
        self.invalidate_find();
        self.touch_tab_recency(id);
        self.suspension_blocked.remove(&id);
        self.mark_state_dirty();
        self.create_engine_tab(id, url);
        let editor_text = if url == "about:blank" { "" } else { url };
        self.address
            .update(cx, |input, cx| input.set_text(editor_text, cx));
        self.requery_find_for_active_tab();
        cx.notify();
        id
    }

    fn new_tab_and_focus_address(&mut self, window: &mut Window, cx: &mut Context<Self>) -> TabId {
        let id = self.new_tab(self.home_target(), false, cx);
        cx.defer_in(window, |this, window, cx| {
            if this
                .state
                .active_tab()
                .is_some_and(|tab| tab.url == "about:blank")
            {
                this.address.update(cx, |input, cx| input.set_text("", cx));
            }
            this.focus_address(window, cx);
        });
        id
    }

    fn cleanup_view_state(&mut self, id: TabId) {
        self.frame_cache.remove(&id);
        self.favicon_cache.remove(&id);
        self.navigation_history.remove(&id);
        self.pending_history_traversal.remove(&id);
        self.pane_sizes.remove(&id);
        self.pane_visibility.remove(&id);
        self.embedder_controls.remove(&id);
        if self.presented_control.is_some_and(|(_, owner)| owner == id) {
            self.presented_control = None;
        }
        if self
            .inflight_file_picker
            .is_some_and(|(_, owner, _)| owner == id)
        {
            self.inflight_file_picker = None;
        }
        if let Some((unload_tab, _)) = &self.unload_dialog
            && *unload_tab == id
        {
            // Explicit close is the leave decision.
            if let Some((_, request)) = self.unload_dialog.take() {
                request.allow();
            }
        }
        self.pending_mouse_inputs.retain(|(tab, _)| *tab != id);
        self.split_selection.retain(|tab| *tab != id);
        self.state.workspace_last_active.retain(|_, tab| *tab != id);
        self.animating_tabs.remove(&id);
        self.tab_recency.retain(|tab| *tab != id);
        self.suspension_checks.remove(&id);
        self.download_probes.remove(&id);
        if self
            .saveable_text_download
            .as_ref()
            .is_some_and(|request| request.tab == id)
        {
            self.saveable_text_download = None;
        }
        if self
            .permission_request
            .as_ref()
            .is_some_and(|(owner, _, _, _)| *owner == id)
            && let Some((_, feature, origin, request)) = self.permission_request.take()
        {
            request.deny();
            self.status = format!("Permission denied for {origin}: {feature} (tab closed)");
        }
        self.suspension_blocked.remove(&id);
        self.state.scroll_offsets.remove(&id);
        self.suspending_tabs.remove(&id);
        self.force_sleep.remove(&id);
        self.manual_sleep.remove(&id);
        self.restore_retry_pending.remove(&id);
        if self.sleep_confirmation == Some(id) {
            self.sleep_confirmation = None;
            self.sleep_confirmation_scroll = None;
        }
        if self._glance == Some(id) {
            self._glance = None;
            self.glance_url = None;
            self.glance_opener = None;
        }
    }

    fn close_tab(&mut self, id: TabId, cx: &mut Context<Self>) {
        self.visibility_epoch += 1;
        self.invalidate_find();
        if self._glance == Some(id) || self.glance_opener == Some(id) {
            self.close_glance();
        }
        if let Some(engine) = &mut self.engine {
            engine.close_tab(id);
            self.wake_engine();
        }
        let closing_active = self.state.active_tab == Some(id);
        self.cleanup_view_state(id);
        self.state.close_tab(id);
        self.mark_state_dirty();
        if let Some(active) = self.state.active_tab {
            let url = self
                .state
                .tab(active)
                .map(|tab| tab.url.clone())
                .unwrap_or_else(|| "about:blank".into());
            self.create_engine_tab(active, &url);
            if closing_active {
                let editor_text = if url == "about:blank" { "" } else { &url };
                self.address
                    .update(cx, |input, cx| input.set_text(editor_text, cx));
                if let Some(engine) = &self.engine {
                    for tab in self
                        .state
                        .tabs
                        .iter()
                        .filter(|tab| tab.workspace == self.state.active_workspace)
                    {
                        engine.set_focused(tab.id, tab.id == active);
                    }
                }
                self.requery_find_for_active_tab();
            }
        } else if closing_active {
            self.address.update(cx, |input, cx| input.set_text("", cx));
        }
    }

    fn reopen_tab(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.state.reopen_closed_tab() {
            self.touch_tab_recency(id);
            self.suspension_blocked.remove(&id);
            self.mark_state_dirty();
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
        if self
            .state
            .tab(id)
            .is_some_and(|tab| tab.lifecycle == TabLifecycle::Suspended)
        {
            self.benchmark_event("restore_click");
        }
        self.visibility_epoch += 1;
        self.invalidate_find();
        self.touch_tab_recency(id);
        self.suspension_blocked.remove(&id);
        // Reactivating the tab ends any close attempt it was subject to: consent
        // recorded for that close must not survive into the tab's next life.
        self.manual_sleep.remove(&id);
        self.force_sleep.remove(&id);
        self.suspending_tabs.remove(&id);
        if let Some(workspace) = self.state.tab(id).map(|tab| tab.workspace) {
            self.state.workspace_last_active.insert(workspace, id);
        }
        let selection_changed = self.state.select_tab(id);
        if selection_changed {
            self.mark_state_dirty();
        }
        if self
            .permission_request
            .as_ref()
            .is_some_and(|(owner, _, _, _)| *owner != id)
            && let Some((_, feature, origin, request)) = self.permission_request.take()
        {
            request.deny();
            self.status = format!("Permission denied for {origin}: {feature} (switched tab)");
        }
        let url = self
            .state
            .tab(id)
            .map(|tab| tab.url.clone())
            .unwrap_or_else(|| "about:blank".into());
        self.create_engine_tab(id, &url);
        let editor_text = if url == "about:blank" { "" } else { &url };
        self.address
            .update(cx, |input, cx| input.set_text(editor_text, cx));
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
        self.requery_find_for_active_tab();
        cx.notify();
    }

    fn step_tab(&mut self, direction: isize, cx: &mut Context<Self>) {
        let ordered: Vec<TabId> = self
            .state
            .ordered_workspace_tabs(self.state.active_workspace)
            .into_iter()
            .map(|tab| tab.id)
            .collect();
        let tabs = if self.state.settings.ctrl_tab_recent {
            recent_workspace_tab_order(&self.tab_recency, &ordered)
        } else {
            ordered
        };
        if let Some(next) = next_tab_candidate(&tabs, self.state.active_tab, direction) {
            self.select_tab(next, cx);
        }
    }

    /// Reloading a crashed tab must rebuild the webview at the stored URL: the
    /// live pipeline after a crash is Servo's replacement crash page, and a
    /// plain engine reload or re-navigation inside it is not guaranteed to
    /// escape the crash pipeline. A fresh webview — the same mechanism sleeping
    /// tabs already restore through — is the deterministic recovery path.
    fn reload_active_engine_tab(&mut self) {
        let Some(id) = self.state.active_tab else {
            return;
        };
        let crashed = self.state.tab(id).is_some_and(|item| {
            item.lifecycle == TabLifecycle::Crashed
                || matches!(item.load, Some(LoadState::Crashed(_)))
        });
        if !crashed {
            log::info!("reload: plain engine reload for live tab");
            if let Some(engine) = &self.engine {
                engine.reload(id);
                self.wake_engine();
            }
            return;
        }
        log::info!("reload: rebuilding crashed tab webview");
        let Some(url) = self.state.tab(id).map(|item| item.url.clone()) else {
            return;
        };
        let (width, height) = self.content_size;
        let zoom = self.state.tab(id).map_or(1.0, |tab| tab.zoom);
        if let Some(engine) = &mut self.engine {
            engine.close_tab(id);
            match engine.create_tab(
                id,
                &url,
                dpi::PhysicalSize::new(width.max(1), height.max(1)),
                1.0,
            ) {
                Ok(()) => {
                    if (zoom - 1.0).abs() > f32::EPSILON {
                        engine.zoom(id, zoom);
                    }
                    if let Some(item) = self.state.tab_mut(id) {
                        item.lifecycle = TabLifecycle::Loaded;
                        item.load = Some(LoadState::Loading);
                    }
                    self.status = "Reloading crashed tab".into();
                    self.mark_state_dirty();
                }
                Err(error) => {
                    log::error!("recreating crashed engine tab failed: {error:#}");
                    self.status = "Could not recreate the crashed tab".into();
                }
            }
            self.wake_engine();
        }
    }

    fn active_engine_call(&self, f: impl FnOnce(&EngineRuntime, TabId)) {
        if let (Some(engine), Some(active)) = (&self.engine, self.state.active_tab) {
            f(engine, active);
            self.wake_engine();
        }
    }

    /// User-visible traversal is bounded by the browser-owned session stack, but
    /// the actual operation is Servo session-history traversal so page state is
    /// preserved. Servo 0.9's embedder-side `can_go_back` mirror can be stale in
    /// multiprocess use, so the engine sends the traversal to the constellation,
    /// which owns authoritative history; `UrlChanged` commits reconcile the index.
    fn navigate_active_history(&mut self, back: bool) {
        let Some(active) = self.state.active_tab else {
            return;
        };
        let Some((entries, current)) = self.navigation_history.get(&active) else {
            self.status = if back {
                "No previous page".into()
            } else {
                "No next page".into()
            };
            return;
        };
        let target_index = if back {
            current.checked_sub(1)
        } else {
            Some(*current + 1).filter(|index| *index < entries.len())
        };
        let Some(url) = target_index.and_then(|index| entries.get(index)).cloned() else {
            self.status = if back {
                "No previous page".into()
            } else {
                "No next page".into()
            };
            return;
        };
        if let Some(engine) = &self.engine {
            self.pending_history_traversal.insert(active, url.clone());
            if if back {
                engine.go_back(active)
            } else {
                engine.go_forward(active)
            } {
                self.status = if back {
                    format!("Going back to {url}")
                } else {
                    format!("Going forward to {url}")
                };
                self.wake_engine();
            } else {
                self.pending_history_traversal.remove(&active);
                self.status = "History tab is no longer available".into();
            }
        }
    }

    fn start_download_probe(&mut self, tab: TabId) {
        let Some(state_tab) = self.state.tab(tab) else {
            return;
        };
        if !(state_tab.url.starts_with("http://") || state_tab.url.starts_with("https://")) {
            return;
        }
        let generation = self.tab_document_generation.get(&tab).copied().unwrap_or(0);
        let url = state_tab.url.clone();
        let cell: DownloadProbeCell = Rc::new(RefCell::new(None));
        let callback_cell = cell.clone();
        let wake = self.engine_wake.clone();
        let issued = self.engine.as_ref().is_some_and(|engine| {
            engine.evaluate(tab, probe_content_type_script(), move |result| {
                let result = result
                    .map_err(|error| format!("{error:?}"))
                    .and_then(|value| match value {
                        servo::JSValue::String(content_type) => Ok(content_type),
                        other => Err(format!("unexpected content type probe result {other:?}")),
                    });
                *callback_cell.borrow_mut() = Some((generation, tab, result));
                let _ = wake.unbounded_send(());
            })
        });
        if issued {
            self.download_probes.insert(tab, (cell, generation, url));
            self.wake_engine();
        }
    }

    fn process_download_probes(&mut self) -> bool {
        let mut completed = Vec::new();
        for (tab, (cell, generation, url)) in &self.download_probes {
            if let Some(result) = cell.borrow_mut().take() {
                completed.push((*tab, *generation, url.clone(), result));
            }
        }
        if completed.is_empty() {
            return false;
        }
        for (tab, generation, url, (_, response_tab, result)) in completed {
            self.download_probes.remove(&tab);
            if response_tab != tab {
                continue;
            }
            let current = self.state.tab(tab).map(|tab| tab.url.clone());
            let current_generation = self.tab_document_generation.get(&tab).copied().unwrap_or(0);
            if current.as_deref() != Some(url.as_str()) || current_generation != generation {
                continue;
            }
            let Ok(content_type) = result else {
                continue;
            };
            if !download_content_type_is_saveable_text(&content_type)
                || download_content_type_is_browser_renderable(&content_type)
            {
                continue;
            }
            // Plain text is rendered inline by Servo. Never interrupt reading with a
            // download modal; keep an explicit save offer in the browser menu instead.
            self.saveable_text_download = Some(DownloadRequest {
                tab,
                url: url.clone(),
                content_type,
                file_name: download_file_name(&url),
                generation,
            });
        }
        true
    }

    fn queue_download_evaluation(
        &self,
        tab: TabId,
        generation: u64,
        script: String,
        cell: DownloadTransferCell,
    ) -> bool {
        let wake = self.engine_wake.clone();
        self.engine.as_ref().is_some_and(|engine| {
            engine.evaluate(tab, script, move |result| {
                let result = result
                    .map_err(|error| format!("{error:?}"))
                    .and_then(|value| match value {
                        servo::JSValue::String(text) => Ok(text),
                        other => Err(format!("unexpected download extraction result {other:?}")),
                    });
                *cell.borrow_mut() = Some((generation, result));
                let _ = wake.unbounded_send(());
            })
        })
    }

    fn begin_confirmed_download(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.download_confirmation.take() else {
            return;
        };
        if self.active_download.is_some() {
            self.status = "Another download is already being prepared".into();
            self.download_confirmation = Some(request);
            cx.notify();
            return;
        }
        let generation = request.generation;
        let cell: DownloadTransferCell = Rc::new(RefCell::new(None));
        let issued = self.queue_download_evaluation(
            request.tab,
            generation,
            download_text_prepare_script().to_string(),
            cell.clone(),
        );
        if issued {
            self.active_download = Some(ActiveDownload {
                request,
                cell,
                text_length: None,
                next_char: 0,
                bytes: Vec::new(),
            });
            self.status = "Preparing consented text download inside the browser profile".into();
            self.wake_engine();
        } else {
            self.status = "Download failed: the source document is no longer available".into();
        }
        cx.notify();
    }

    fn cancel_active_download(&mut self) {
        let Some(active) = self.active_download.take() else {
            return;
        };
        let request = active.request;
        if let Some(engine) = self.engine.as_ref() {
            engine.evaluate(request.tab, download_text_cleanup_script(), |_| {});
        }
        self.state.downloads.push(zen_state::Download {
            id: uuid::Uuid::new_v4().to_string(),
            url: request.url,
            path: String::new(),
            state: DownloadState::Cancelled,
            received: 0,
            total: None,
            file_name: request.file_name,
            content_type: request.content_type,
            created_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs().min(i64::MAX as u64) as i64)
                .unwrap_or(0),
        });
        self.status = "Download cancelled before anything was written".into();
        self.mark_state_dirty();
    }

    fn retry_failed_download(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(download) = self
            .state
            .downloads
            .iter()
            .find(|download| download.id == id)
            .cloned()
        else {
            return;
        };
        if !matches!(download.state, DownloadState::Failed(_)) {
            self.status = "Only failed downloads can be retried".into();
            cx.notify();
            return;
        }
        let Some(active) = self.state.active_tab else {
            self.status = "Retry needs the source page open in the active tab".into();
            cx.notify();
            return;
        };
        if self.state.tab(active).map(|tab| tab.url.as_str()) != Some(download.url.as_str()) {
            self.status = "Retry needs the original source page open in the active tab".into();
            cx.notify();
            return;
        }
        let generation = self
            .tab_document_generation
            .get(&active)
            .copied()
            .unwrap_or(0);
        self.download_confirmation = Some(DownloadRequest {
            tab: active,
            url: download.url,
            content_type: download.content_type,
            file_name: download.file_name,
            generation,
        });
        self.status = "Review the explicit retry confirmation before saving text again".into();
        cx.notify();
    }

    fn finish_download_record(
        &mut self,
        request: DownloadRequest,
        outcome: Result<Vec<u8>, String>,
    ) -> bool {
        let mut record = zen_state::Download {
            id: uuid::Uuid::new_v4().to_string(),
            url: request.url.clone(),
            path: String::new(),
            state: DownloadState::Failed("not written".into()),
            received: 0,
            total: None,
            file_name: request.file_name.clone(),
            content_type: request.content_type.clone(),
            created_unix: std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|duration| duration.as_secs().min(i64::MAX as u64) as i64)
                .unwrap_or(0),
        };
        let outcome = outcome.and_then(|bytes| {
            if bytes.is_empty() {
                return Err("empty download".into());
            }
            if bytes.len() > 10 * 1024 * 1024 {
                return Err("text download exceeds the 10 MiB safety limit".into());
            }
            let root = self.profile.root.join("downloads");
            std::fs::create_dir_all(&root)
                .map_err(|error| format!("creating download directory: {error}"))?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(&root, std::fs::Permissions::from_mode(0o700));
            }
            let path = write_unique_download_atomic(&root, &request.file_name, &bytes)?;
            Ok((path, bytes.len() as u64))
        });
        match outcome {
            Ok((path, received)) => {
                record.path = path.display().to_string();
                record.state = DownloadState::Complete;
                record.received = received;
                record.total = Some(received);
                self.status = format!(
                    "Download saved inside the browser profile as {}. It was not executed.",
                    path.display()
                );
            }
            Err(error) => {
                record.state = DownloadState::Failed(error.clone());
                self.status =
                    format!("Download failed safely; nothing executable was written: {error}");
            }
        }
        self.state.downloads.push(record);
        if self.state.downloads.len() > 200 {
            let excess = self.state.downloads.len() - 200;
            self.state.downloads.drain(..excess);
        }
        self.mark_state_dirty();
        true
    }

    fn process_active_download(&mut self) -> bool {
        let Some(active) = &self.active_download else {
            return false;
        };
        let Some((generation, result)) = active.cell.borrow_mut().take() else {
            return false;
        };
        let Some(mut active) = self.active_download.take() else {
            return false;
        };
        let request = active.request.clone();
        if generation != request.generation {
            return self.finish_download_record(
                request,
                Err("download response generation mismatch".into()),
            );
        }
        let value = match result {
            Ok(value) => value,
            Err(error) => return self.finish_download_record(request, Err(error)),
        };
        if let Some(error) = value.strip_prefix("ERROR:") {
            return self.finish_download_record(
                request,
                Err(format!("page text extraction failed: {error}")),
            );
        }

        let Some(text_length) = active.text_length else {
            let Some(length_text) = value.strip_prefix("LEN:") else {
                return self.finish_download_record(
                    request,
                    Err("download preparation returned no text length".into()),
                );
            };
            let Ok(text_length) = length_text.parse::<usize>() else {
                return self.finish_download_record(
                    request,
                    Err("download preparation returned an invalid text length".into()),
                );
            };
            active.text_length = Some(text_length);
            let end = text_length.min(DOWNLOAD_CHUNK_CHARS);
            let script = download_text_chunk_script(0, end);
            if self.queue_download_evaluation(
                request.tab,
                request.generation,
                script,
                active.cell.clone(),
            ) {
                self.status = "Preparing consented text download inside the browser profile".into();
                self.active_download = Some(active);
                self.wake_engine();
                return true;
            }
            return self.finish_download_record(
                request,
                Err("the source document is no longer available".into()),
            );
        };

        let (chunk_end, encoded) = match parse_download_chunk_response(&value) {
            Ok(chunk) => chunk,
            Err(error) => return self.finish_download_record(request, Err(error)),
        };
        if chunk_end <= active.next_char || chunk_end > text_length {
            return self.finish_download_record(
                request,
                Err("download chunk boundary did not advance".into()),
            );
        }
        let chunk = match base64_decode(encoded) {
            Ok(chunk) => chunk,
            Err(error) => return self.finish_download_record(request, Err(error)),
        };
        active.bytes.extend_from_slice(&chunk);
        if active.bytes.len() > 10 * 1024 * 1024 {
            return self.finish_download_record(
                request,
                Err("text download exceeds the 10 MiB safety limit".into()),
            );
        }
        active.next_char = chunk_end;
        if active.next_char < text_length {
            let end = (active.next_char + DOWNLOAD_CHUNK_CHARS).min(text_length);
            let script = download_text_chunk_script(active.next_char, end);
            if self.queue_download_evaluation(
                request.tab,
                request.generation,
                script,
                active.cell.clone(),
            ) {
                self.status = format!(
                    "Preparing consented text download inside the browser profile ({}%)",
                    active.next_char.saturating_mul(100) / text_length.max(1)
                );
                self.active_download = Some(active);
                self.wake_engine();
                return true;
            }
            return self.finish_download_record(
                request,
                Err("the source document is no longer available".into()),
            );
        }
        if let Some(engine) = self.engine.as_ref() {
            engine.evaluate(request.tab, download_text_cleanup_script(), |_| {});
        }
        self.finish_download_record(request, Ok(std::mem::take(&mut active.bytes)))
    }

    fn address_matches(&self, query: &str) -> Vec<(String, String)> {
        address_matches_entries(
            query,
            &self.state.tabs,
            &self.state.bookmarks,
            &self.state.history,
        )
    }

    /// Single shared open/close path for the command palette: opening always starts
    /// with a fresh query and selection, so stale text can never leak into commands.
    fn toggle_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_palette = !self.show_palette;
        if self.show_palette {
            self.palette_selection = 0;
            self.palette_input
                .update(cx, |input, cx| input.set_text("", cx));
            let focus = self.palette_input.read(cx).focus().clone();
            window.focus(&focus, cx);
        } else {
            window.focus(&self.web_focus.clone(), cx);
        }
        cx.notify();
    }

    fn step_palette_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let query = self.palette_input.read(cx).text().to_string();
        let count = self.state.search_tabs(&query).len().min(12);
        if count == 0 {
            self.palette_selection = 0;
        } else {
            let len = count + 1;
            let current = self.palette_selection.min(len - 1) as isize;
            self.palette_selection = (current + delta).rem_euclid(len as isize) as usize;
            // Rows are direct children of the scroll container; selection 0 means the
            // typed-query action, so row N maps to child index N - 1.
            if self.palette_selection > 0 {
                self.palette_scroll
                    .scroll_to_item(self.palette_selection - 1);
            } else {
                self.palette_scroll.scroll_to_item(0);
            }
        }
        cx.notify();
    }

    fn step_address_selection(&mut self, delta: isize, window: &Window, cx: &mut Context<Self>) {
        if self.show_palette && self.palette_input.read(cx).focus().is_focused(window) {
            self.step_palette_selection(delta, cx);
            return;
        }
        if !self.address.read(cx).focus().is_focused(window) {
            return;
        }
        let query = self.address.read(cx).text().to_string();
        let count = self.address_matches(&query).len();
        if count == 0 {
            self.address_selection = 0;
            return;
        }
        let len = count + 1;
        let current = self.address_selection.min(len - 1) as isize;
        self.address_selection = (current + delta).rem_euclid(len as isize) as usize;
        cx.notify();
    }

    fn cancel_address_input(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.reader_document.is_some() {
            self.close_overlays(window, cx);
            return;
        }
        self.address_query.clear();
        self.address_selection = 0;
        if let Some(url) = self
            .state
            .active_tab
            .and_then(|tab| self.state.tab(tab))
            .map(|tab| tab.url.clone())
        {
            self.address.update(cx, |input, cx| input.set_text(url, cx));
        }
        window.focus(&self.web_focus.clone(), cx);
        cx.notify();
    }

    fn focus_address(&self, window: &mut Window, cx: &mut Context<Self>) {
        let focus = self.address.read(cx).focus().clone();
        window.focus(&focus, cx);
        window.defer(cx, |window, cx| {
            window.dispatch_action(Box::new(ely_core::forms::SelectAll), cx);
        });
    }

    fn toggle_theme(&mut self, cx: &mut Context<Self>) {
        let dark = !cx.theme().is_dark();
        Theme::set_mode_now(if dark { Mode::Dark } else { Mode::Light }, cx);
        self.state.settings.theme = if dark {
            ThemeMode::Dark
        } else {
            ThemeMode::Light
        };
        self.mark_state_dirty();
        if let Some(engine) = &self.engine {
            let effective_dark = match self.state.settings.theme {
                ThemeMode::Dark => true,
                ThemeMode::Light => false,
                ThemeMode::System => self.system_dark,
            };
            engine.theme(effective_dark);
        }
    }

    fn apply_theme(&mut self, cx: &mut Context<Self>) {
        let dark = match self.state.settings.theme {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => self.system_dark,
        };
        Theme::set_mode_now(if dark { Mode::Dark } else { Mode::Light }, cx);
        if let Some(engine) = &self.engine {
            engine.theme(dark);
        }
        cx.notify();
    }

    fn toggle_compact(&mut self, cx: &mut Context<Self>) {
        self.state.settings.compact = match self.state.settings.compact {
            CompactMode::Off => CompactMode::HideBoth,
            _ => CompactMode::Off,
        };
        self.mark_state_dirty();
        cx.notify();
    }

    fn toggle_floating_sidebar(&mut self, cx: &mut Context<Self>) {
        self.state.settings.compact = match self.state.settings.compact {
            CompactMode::HideSidebar => CompactMode::Off,
            _ => CompactMode::HideSidebar,
        };
        self.mark_state_dirty();
        cx.notify();
    }

    fn toggle_pin_active(&mut self, cx: &mut Context<Self>) {
        if let Some(active) = self.state.active_tab {
            self.state.toggle_pinned(active);
            self.mark_state_dirty();
        }
        cx.notify();
    }

    fn close_all_unpinned(&mut self, cx: &mut Context<Self>) {
        let workspace = self.state.active_workspace;
        let close: Vec<_> = self
            .state
            .ordered_workspace_tabs(workspace)
            .into_iter()
            .filter(|tab| !tab.pinned && !tab.essential)
            .map(|tab| tab.id)
            .collect();
        let count = close.len();
        for id in close {
            self.close_tab(id, cx);
        }
        self.status = if count == 0 {
            "No unpinned tabs to close".into()
        } else {
            format!("Closed {count} unpinned tab(s); pinned and essential tabs stayed open")
        };
        cx.notify();
    }

    fn select_tab_number(&mut self, number: usize, last: bool, cx: &mut Context<Self>) {
        let tabs: Vec<_> = self
            .state
            .ordered_workspace_tabs(self.state.active_workspace)
            .into_iter()
            .map(|tab| tab.id)
            .collect();
        let index = if last {
            tabs.len().saturating_sub(1)
        } else {
            number.saturating_sub(1)
        };
        if let Some(id) = tabs.get(index).copied() {
            self.select_tab(id, cx);
        }
    }

    fn step_workspace(&mut self, direction: isize, cx: &mut Context<Self>) {
        if self.state.workspaces.len() < 2 {
            self.status = "Only one workspace exists".into();
            cx.notify();
            return;
        }
        let current = self
            .state
            .workspaces
            .iter()
            .position(|workspace| workspace.id == self.state.active_workspace)
            .unwrap_or(0) as isize;
        let next = (current + direction).rem_euclid(self.state.workspaces.len() as isize) as usize;
        let id = self.state.workspaces[next].id;
        self.select_workspace(id, cx);
    }

    fn open_tab_rename(&mut self, tab: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .state
            .tab(tab)
            .map(|item| {
                item.custom_label
                    .clone()
                    .unwrap_or_else(|| item.display_title().to_string())
            })
            .unwrap_or_default();
        self.tab_renaming = Some(tab);
        self.tab_menu = None;
        self.tab_name_input.update(cx, |input, cx| {
            input.set_text("", cx);
            input.set_placeholder(current, cx);
        });
        let focus = self.tab_name_input.read(cx).focus().clone();
        window.focus(&focus, cx);
        window.defer(cx, |window, cx| {
            window.dispatch_action(Box::new(ely_core::forms::SelectAll), cx);
        });
        cx.notify();
    }

    fn confirm_tab_rename(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(tab) = self.tab_renaming.take() {
            let label = name.trim();
            if let Some(item) = self.state.tab_mut(tab) {
                item.custom_label = if label.is_empty() {
                    None
                } else {
                    Some(label.to_string())
                };
                self.status = if label.is_empty() {
                    "Tab label reset".into()
                } else {
                    "Tab label updated".into()
                };
                self.mark_state_dirty();
            }
        }
        cx.notify();
    }

    fn open_workspace_rename(
        &mut self,
        workspace: zen_state::WorkspaceId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let current = self
            .state
            .workspaces
            .iter()
            .find(|item| item.id == workspace)
            .map(|item| item.name.clone())
            .unwrap_or_default();
        self.workspace_editing = Some(workspace);
        self.workspace_name_input.update(cx, |input, cx| {
            input.set_text("", cx);
            input.set_placeholder(current, cx);
        });
        let focus = self.workspace_name_input.read(cx).focus().clone();
        window.focus(&focus, cx);
        window.defer(cx, |window, cx| {
            window.dispatch_action(Box::new(ely_core::forms::SelectAll), cx);
        });
        cx.notify();
    }

    fn confirm_workspace_rename(&mut self, name: &str, cx: &mut Context<Self>) {
        if let Some(workspace) = self.workspace_editing.take() {
            if self.state.rename_workspace(workspace, name) {
                self.mark_state_dirty();
                self.status = "Workspace renamed".into();
            } else {
                self.status = "Workspace name cannot be empty".into();
            }
        }
        cx.notify();
    }

    fn submit_workspace_create(&mut self, cx: &mut Context<Self>) -> bool {
        let color_index = self
            .workspace_create_color_index
            .min(WORKSPACE_CREATE_COLORS.len() - 1);
        let icon_index = self
            .workspace_create_icon_index
            .min(WORKSPACE_CREATE_ICONS.len() - 1);
        let selected_color = WORKSPACE_CREATE_COLORS[color_index];
        let selected_icon = WORKSPACE_CREATE_ICONS[icon_index];
        let name = self.workspace_name_input.read(cx).text().to_string();
        let updated = if let Some(editing) = self.workspace_create_editing {
            self.state
                .update_workspace(editing, name, selected_color, selected_icon)
        } else {
            self.state
                .create_workspace_validated(name, selected_color, selected_icon)
                .is_some()
        };
        if updated {
            self.workspace_create_open = false;
            self.workspace_create_editing = None;
            self.status = "Workspace saved".into();
            self.mark_state_dirty();
            if self.state.active_tab.is_none() {
                self.new_tab("about:blank", false, cx);
            }
        } else {
            self.status = "Workspace name, icon and color must be valid".into();
        }
        cx.notify();
        updated
    }

    fn confirm_workspace_delete(&mut self, cx: &mut Context<Self>) {
        if let Some(workspace) = self.workspace_delete_confirmation.take() {
            if self.state.delete_workspace_close_tabs(workspace) {
                self.mark_state_dirty();
                if let Some(active) = self.state.active_tab {
                    self.select_tab(active, cx);
                }
                self.status = "Workspace deleted; its tabs were closed".into();
            } else {
                self.status = "The last workspace cannot be deleted".into();
            }
        }
        cx.notify();
    }

    fn select_workspace_number(&mut self, number: usize, cx: &mut Context<Self>) {
        if let Some(workspace) = self.state.workspaces.get(number.saturating_sub(1)) {
            let id = workspace.id;
            self.select_workspace(id, cx);
        }
    }

    fn set_tab_muted(&mut self, tab: TabId, muted: bool, cx: &mut Context<Self>) {
        if let Some(item) = self.state.tab_mut(tab) {
            item.muted = muted;
        }
        let script = format!(
            "document.querySelectorAll('audio,video').forEach(media => media.muted = {muted}); 'ok'"
        );
        if let Some(engine) = &self.engine {
            engine.evaluate(tab, script, |_| {});
            self.wake_engine();
        }
        self.status = if muted {
            "Tab media muted; Servo has no browser-wide audio-stream mute API".into()
        } else {
            "Tab media unmuted".into()
        };
        self.mark_state_dirty();
        cx.notify();
    }

    fn copy_active_url(&mut self, markdown: bool, cx: &mut Context<Self>) {
        if let Some(tab) = self.state.active_tab().cloned() {
            let copied = if markdown {
                format!("[{}]({})", tab.display_title(), tab.url)
            } else {
                tab.url.clone()
            };
            cx.write_to_clipboard(gpui::ClipboardItem::new_string(copied));
            self.status = if markdown {
                "Copied page link as Markdown".into()
            } else {
                "Copied page URL".into()
            };
        }
        cx.notify();
    }

    fn expand_glance(&mut self, cx: &mut Context<Self>) {
        if let Some(url) = self.glance_url.clone() {
            self.close_glance();
            self.new_tab(&url, false, cx);
        }
    }

    fn spawn_isolated_profile_window(&mut self) {
        if self.private {
            self.status = "Separate persistent profiles are disabled in private windows".into();
            return;
        }
        self.spawn_window_process(&["--context", "isolated", "--blank"]);
    }

    fn spawn_window_process(&mut self, extra_args: &[&str]) {
        match std::env::current_exe() {
            Ok(exe) => {
                let mut command = std::process::Command::new(exe);
                let explicit_mode = extra_args
                    .iter()
                    .any(|arg| matches!(*arg, "--private" | "--context"));
                if !explicit_mode {
                    if self.private {
                        command.arg("--private");
                    } else if let Some(context) = self.profile.context_name() {
                        command.args(["--context", &context]);
                    }
                }
                command.args(extra_args);
                match command.spawn() {
                    Ok(_) => self.status = "Opened a new browser window".into(),
                    Err(error) => {
                        log::error!("failed to spawn additional window process: {error:#}");
                        self.status = "Could not open a new browser window".into();
                    }
                }
            }
            Err(error) => {
                log::error!("failed to locate browser executable: {error:#}");
                self.status = "Could not locate the browser executable".into();
            }
        }
    }

    fn force_reload_active(&mut self, cx: &mut Context<Self>) {
        self.reload_active_engine_tab();
        self.status = "Reloaded; Servo 0.9 exposes no cache-bypass reload control".into();
        cx.notify();
    }

    fn home_target(&self) -> &'static str {
        self.state.settings.home_page.url()
    }

    fn open_first_library_match(&mut self, cx: &mut Context<Self>) {
        let query = self.library_query.clone();
        let url = if self.show_history {
            self.state
                .history
                .iter()
                .rev()
                .find(|entry| library_text_matches(&query, &[&entry.title, &entry.url]))
                .map(|entry| entry.url.clone())
        } else if self.show_downloads {
            None
        } else {
            self.state
                .bookmarks
                .iter()
                .rev()
                .find(|bookmark| {
                    library_text_matches(
                        &query,
                        &[&bookmark.title, &bookmark.url, &bookmark.folder],
                    )
                })
                .map(|bookmark| bookmark.url.clone())
        };
        if let Some(url) = url {
            self.navigate_active(&url, cx);
            self.show_history = false;
            self.show_downloads = false;
            self.show_bookmarks = false;
        } else if self.show_downloads {
            self.status =
                "Download rows expose metadata and explicit actions, not open-on-Enter".into();
            cx.notify();
        }
    }

    fn open_bookmark_edit(&mut self, id: &str, cx: &mut Context<Self>) {
        let Some(bookmark) = self
            .state
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.id == id)
            .cloned()
        else {
            self.status = "Bookmark no longer exists".into();
            cx.notify();
            return;
        };
        self.bookmark_editing = Some(id.to_string());
        self.bookmark_focus_pending = true;
        self.bookmark_title_input.update(cx, |input, cx| {
            input.set_text(bookmark.title, cx);
        });
        self.bookmark_url_input.update(cx, |input, cx| {
            input.set_text(bookmark.url, cx);
        });
        self.bookmark_folder_input.update(cx, |input, cx| {
            input.set_text(bookmark.folder, cx);
        });
        cx.notify();
    }

    /// Zen-style Ctrl+D/bookmark action: create the bookmark once, then open a
    /// focused name/folder/URL editor instead of silently toggling it away. The
    /// Library row and delete controls remain the explicit removal path.
    fn open_bookmark_editor_for_tab(&mut self, tab: TabId, cx: &mut Context<Self>) {
        let Some(item) = self.state.tab(tab).cloned() else {
            self.status = "Tab no longer exists".into();
            cx.notify();
            return;
        };
        let existing = self
            .state
            .bookmarks
            .iter()
            .find(|bookmark| bookmark.url == item.url)
            .map(|bookmark| bookmark.id.clone());
        let id = existing.or_else(|| {
            self.state
                .add_bookmark(item.url.clone(), item.display_title(), "Bookmarks")
        });
        if let Some(id) = id {
            self.mark_state_dirty();
            self.open_bookmark_edit(&id, cx);
        } else {
            self.status = "This page cannot be bookmarked".into();
            cx.notify();
        }
    }

    fn confirm_bookmark_edit(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.bookmark_editing.clone() else {
            return;
        };
        let title = self.bookmark_title_input.read(cx).text().to_string();
        let url = self.bookmark_url_input.read(cx).text().to_string();
        let folder = self.bookmark_folder_input.read(cx).text().to_string();
        if self.state.update_bookmark(&id, title, url, folder) {
            self.bookmark_editing = None;
            self.status = "Bookmark updated".into();
            self.mark_state_dirty();
        } else {
            self.status =
                "Bookmark not changed: title, unique valid HTTP(S) URL and folder are required"
                    .into();
        }
        cx.notify();
    }

    fn confirm_history_delete(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.history_delete_confirmation.take() else {
            return;
        };
        match request {
            HistoryDeleteRequest::Url(url) => {
                if self.state.remove_history_url(&url) {
                    self.status = "History entries for the URL were deleted".into();
                } else {
                    self.status = "History URL no longer exists".into();
                }
            }
            HistoryDeleteRequest::Range {
                start_unix,
                end_unix,
                label,
            } => {
                let removed = self.state.remove_history_range(start_unix, end_unix);
                self.status = format!("Deleted {removed} history entries for {label}");
            }
        }
        self.mark_state_dirty();
        cx.notify();
    }

    fn open_downloads_folder(&mut self) {
        let root = self.profile.root.join("downloads");
        match std::process::Command::new("xdg-open").arg(&root).spawn() {
            Ok(_) => {
                self.status =
                    "Opened the bounded profile downloads folder; files are never executed".into()
            }
            Err(error) => {
                log::error!("failed to open downloads folder: {error:#}");
                self.status = "Could not open the profile downloads folder".into();
            }
        }
    }

    fn toggle_reader(&mut self, cx: &mut Context<Self>) {
        if self.reader_document.take().is_some() {
            self.status = "Reader view closed".into();
            cx.notify();
            return;
        }
        let Some(active) = self.state.active_tab else {
            self.status = "No active tab for reader mode".into();
            cx.notify();
            return;
        };
        let Some(tab) = self.state.tab(active) else {
            return;
        };
        let url = tab.url.clone();
        let loopback = servo::ServoUrl::parse(&url)
            .ok()
            .and_then(|parsed| parsed.host_str().map(|host| host.to_string()))
            .is_some_and(|host| host == "localhost" || host == "::1" || host.starts_with("127."));
        if !loopback {
            self.status = "Reader mode is limited to already loaded controlled loopback pages in this preview".into();
            cx.notify();
            return;
        }
        self.reader_generation = self.reader_generation.wrapping_add(1);
        let generation = self.reader_generation;
        *self.reader_result.borrow_mut() = None;
        let cell = self.reader_result.clone();
        let wake = self.engine_wake.clone();
        let script = r#"(() => {
            if (!document || !document.body || !/^text\/html/.test(document.contentType || '')) {
                return JSON.stringify({ok:false,error:'Reader mode supports local HTML articles only'});
            }
            const root = document.querySelector('article') || document.querySelector('main') || document.body;
            const text = (root.innerText || '').replace(/\n{3,}/g, '\n\n').trim();
            if (text.length < 80) {
                return JSON.stringify({ok:false,error:'This page does not contain enough readable article text'});
            }
            return JSON.stringify({ok:true,title:document.title || 'Reader',text:text.slice(0,40000),truncated:text.length > 40000});
        })()"#;
        let issued = self.engine.as_ref().is_some_and(|engine| {
            engine.evaluate(active, script, move |result| {
                let result = result
                    .map_err(|error| format!("{error:?}"))
                    .and_then(|value| match value {
                        servo::JSValue::String(payload) => Ok(payload),
                        other => Err(format!("unexpected reader extraction result {other:?}")),
                    });
                *cell.borrow_mut() = Some((generation, active, url.clone(), result));
                let _ = wake.unbounded_send(());
            })
        });
        if issued {
            self.status = "Extracting local reader view…".into();
            self.wake_engine();
        } else {
            self.status = "Reader mode is unavailable because the engine page is not loaded".into();
        }
        cx.notify();
    }

    fn go_home(&mut self, cx: &mut Context<Self>) {
        let target = self.home_target();
        self.navigate_active(target, cx);
        self.status = if target == "about:blank" {
            "Opened the local blank home page".into()
        } else {
            "Opened the controlled loopback home fixture".into()
        };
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
                self.mark_state_dirty();
            }
            self.active_engine_call(|engine, id| {
                engine.zoom(id, zoom);
            });
            cx.notify();
        }
    }

    /// Invalidate any in-flight find query: responses tagged with an older generation
    /// or a different tab are discarded instead of overwriting fresh state.
    fn invalidate_find(&mut self) {
        self.find_generation = self.find_generation.wrapping_add(1);
        self.find_matches = None;
        self.find_failed = false;
    }

    /// Tab activation changes which page the query applies to: re-run the open
    /// query against the newly active tab instead of showing stale counts or a
    /// perpetual loading indicator.
    fn requery_find_for_active_tab(&mut self) {
        if self.find_visible && !self.find_query_text.trim().is_empty() {
            let query = self.find_query_text.clone();
            self.find_in_page(&query);
        }
    }

    fn find_in_page(&mut self, query: &str) {
        self.find_generation = self.find_generation.wrapping_add(1);
        let generation = self.find_generation;
        self.find_matches = None;
        self.find_failed = false;
        *self.find_result.borrow_mut() = None;
        if query.trim().is_empty() {
            return;
        }
        let script = find_count_script(query);
        let result_cell = self.find_result.clone();
        let query_owned = query.to_string();
        // The response lands inside a later engine pump; waking here guarantees
        // the applying pump runs even on a fully idle page (no rAF/video activity).
        let wake = self.engine_wake.clone();
        let mut issued = false;
        if let (Some(engine), Some(active)) = (&self.engine, self.state.active_tab) {
            let cell = result_cell.clone();
            if engine.evaluate(active, script, move |result| {
                if let Ok(servo::JSValue::Number(count)) = result {
                    *cell.borrow_mut() = Some((generation, active, count.max(0.0) as usize));
                } else {
                    log::warn!(
                        "find-in-page evaluation failed for query {query_owned:?}: {result:?}"
                    );
                    *cell.borrow_mut() = Some((generation, active, usize::MAX));
                }
                let _ = wake.unbounded_send(());
            }) {
                issued = true;
                self.wake_engine();
            }
        }
        if !issued {
            // No engine or no webview for the active tab: say so instead of
            // showing a perpetual loading indicator.
            if let Some(active) = self.state.active_tab {
                *result_cell.borrow_mut() = Some((generation, active, usize::MAX));
            } else {
                self.find_failed = true;
            }
        }
    }

    /// Step the in-page find selection. Servo 0.9 has no `window.find`, so stepping
    /// is a real TreeWalker/Range/Selection implementation evaluated in the page:
    /// the selection object genuinely changes (and scrolls into view); whether the
    /// highlight is painted depends on Servo's selection rendering.
    fn find_step(&mut self, backwards: bool) {
        let query = self.find_query_text.clone();
        if query.trim().is_empty() {
            return;
        }
        let script = find_step_script(&query, backwards);
        self.active_engine_call(|engine, id| {
            engine.evaluate(id, script, |_| {});
        });
    }

    fn execute_palette_query(&mut self, query: &str, cx: &mut Context<Self>) {
        let query_lower = query.to_lowercase();
        if matches!(
            query_lower.as_str(),
            "new split"
                | "new split view"
                | "new empty split"
                | "new empty split view"
                | "empty split"
        ) {
            self.new_empty_split(cx);
            self.show_palette = false;
            cx.notify();
            return;
        }
        if matches!(
            query_lower.as_str(),
            "isolated profile"
                | "new isolated profile"
                | "separate profile"
                | "new isolated-profile window"
        ) {
            self.spawn_isolated_profile_window();
            self.show_palette = false;
            cx.notify();
            return;
        }
        if query_lower == "ungroup" || query_lower.starts_with("group") {
            self.run_group_command(query.trim(), cx);
            self.show_palette = false;
            cx.notify();
            return;
        }
        let matches = self.state.search_tabs(query);
        let index = self.palette_selection.min(matches.len());
        if index > 0 && index <= matches.len() {
            let tab = matches[index - 1].id;
            self.select_tab(tab, cx);
        } else if let Some(tab) = matches.first().copied().map(|tab| tab.id) {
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

    /// Palette-driven group commands, always operating on the active tab. They never
    /// close pages: `ungroup` dissolves the group entity only.
    fn run_group_command(&mut self, query: &str, _cx: &mut Context<Self>) {
        let lower = query.to_lowercase();
        let Some(active) = self.state.active_tab else {
            self.status = "No active tab to group".into();
            return;
        };
        let rest = query
            .split_whitespace()
            .skip(2)
            .collect::<Vec<_>>()
            .join(" ");
        if lower == "ungroup" {
            let group = self.state.tab(active).and_then(|tab| tab.group.clone());
            match group {
                Some(group) if self.state.ungroup(&group) => {
                    self.status = "Group dissolved; tabs kept open".into();
                    self.mark_state_dirty();
                }
                _ => self.status = "Active tab is not in a group".into(),
            }
            return;
        }
        if lower.starts_with("group new") || lower == "group" {
            if self
                .state
                .tab(active)
                .is_some_and(|tab| tab.pinned || tab.essential)
            {
                self.status = "Pinned and essential tabs cannot be grouped".into();
                return;
            }
            let workspace = self.state.active_workspace;
            let name = if lower == "group" {
                String::new()
            } else {
                rest.clone()
            };
            // A name matching an existing group in this workspace reuses it, so the
            // palette is also the keyboard path for adding tabs to existing groups.
            let existing = if name.is_empty() {
                None
            } else {
                self.state
                    .tab_groups
                    .iter()
                    .find(|group| {
                        group.workspace == workspace && group.name.eq_ignore_ascii_case(&name)
                    })
                    .map(|group| group.id.clone())
            };
            let reused = existing.is_some();
            let group = existing.or_else(|| self.state.create_group(workspace, &name));
            if let Some(group) = group {
                if self.state.assign_tab_to_group(active, &group) {
                    let label = self
                        .state
                        .group(&group)
                        .map(|group| group.name.clone())
                        .unwrap_or_default();
                    self.status = format!("Active tab moved to group {label}");
                    self.mark_state_dirty();
                } else {
                    // Only dissolve a group this command created; never destroy a
                    // pre-existing group because one assignment failed.
                    if !reused {
                        self.state.ungroup(&group);
                    }
                    self.status = "Active tab cannot be grouped here".into();
                }
            }
            return;
        }
        if lower.starts_with("group rename") {
            let group = self.state.tab(active).and_then(|tab| tab.group.clone());
            match group {
                Some(group) if !rest.is_empty() && self.state.rename_group(&group, &rest) => {
                    self.status = format!("Group renamed to {rest}");
                    self.mark_state_dirty();
                }
                Some(_) => self.status = "Usage: group rename <name>".into(),
                None => self.status = "Active tab is not in a group".into(),
            }
            return;
        }
        if lower.starts_with("group remove") {
            if self.state.remove_tab_from_group(active) {
                self.status = "Tab removed from group".into();
                self.mark_state_dirty();
            } else {
                self.status = "Active tab is not in a group".into();
            }
            return;
        }
        self.status =
            "Commands: group [new] <name>, group rename <name>, group remove, ungroup".into();
    }

    fn new_empty_split(&mut self, cx: &mut Context<Self>) {
        self.visibility_epoch += 1;
        let Some(active) = self.state.active_tab else {
            self.status = "New empty split needs an active tab".into();
            cx.notify();
            return;
        };
        if self
            .state
            .tab(active)
            .is_none_or(|tab| tab.workspace != self.state.active_workspace)
        {
            self.status = "Active tab is outside the current workspace".into();
            cx.notify();
            return;
        }
        if self
            .state
            .split_for_tab(active)
            .is_some_and(|group| group.tabs.len() >= 4)
        {
            self.status = "Split view already has four panes".into();
            cx.notify();
            return;
        }
        let Some((blank, group_id)) = self
            .state
            .new_empty_split_tab(active, SplitLayout::Horizontal)
        else {
            self.status = "Could not create empty split".into();
            cx.notify();
            return;
        };
        if let Some(group) = self
            .state
            .split_groups
            .iter()
            .find(|group| group.id == group_id)
            .cloned()
        {
            for id in group.tabs {
                if let Some(tab) = self.state.tab(id) {
                    let url = tab.url.clone();
                    self.create_engine_tab(id, &url);
                }
                self.state.ensure_group_expanded_for_tab(id);
            }
        }
        self.split_selection.clear();
        self.select_tab(blank, cx);
        self.address.update(cx, |input, cx| input.set_text("", cx));
        self.empty_split_focus_pending = Some(blank);
        self.status = "New empty split created".into();
        self.mark_state_dirty();
        cx.notify();
    }

    fn empty_split_candidates(&self) -> Vec<TabId> {
        let Some(active) = self.state.active_tab else {
            return Vec::new();
        };
        let Some(active_tab) = self.state.tab(active) else {
            return Vec::new();
        };
        if active_tab.url != "about:blank" || self.state.split_for_tab(active).is_none() {
            return Vec::new();
        }
        self.state
            .ordered_workspace_tabs(self.state.active_workspace)
            .into_iter()
            .filter(|tab| {
                tab.id != active
                    && tab.private == active_tab.private
                    && self.state.split_for_tab(tab.id).is_none()
            })
            .map(|tab| tab.id)
            .collect()
    }

    fn open_empty_split_picker(&mut self, cx: &mut Context<Self>) {
        if self.empty_split_candidates().is_empty() {
            self.status = "No unsplit tab in this workspace can replace the empty pane".into();
        } else {
            self.split_picker_open = true;
            self.show_menu = false;
            self.tab_menu = None;
        }
        cx.notify();
    }

    fn replace_empty_split_pane(&mut self, replacement: TabId, cx: &mut Context<Self>) {
        let Some(blank) = self.state.active_tab else {
            return;
        };
        if !self.empty_split_candidates().contains(&replacement)
            || !self.state.replace_split_tab(blank, replacement)
        {
            self.status = "That tab cannot replace this empty split pane; nothing changed".into();
            cx.notify();
            return;
        }
        self.split_picker_open = false;
        if let Some(engine) = &mut self.engine {
            engine.close_tab(blank);
        }
        self.cleanup_view_state(blank);
        self.state.close_tab(blank);
        self.select_tab(replacement, cx);
        self.status =
            "Empty split pane replaced with the selected tab; layout and ratio preserved".into();
        self.mark_state_dirty();
        cx.notify();
    }

    fn split_active_with_recent(&mut self, layout: SplitLayout, cx: &mut Context<Self>) {
        self.visibility_epoch += 1;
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
            let fallback_count = if layout == SplitLayout::Grid { 4 } else { 2 };
            selected = workspace_tabs
                .iter()
                .copied()
                .filter(|id| *id == active || !selected.contains(id))
                .take(fallback_count)
                .collect();
            if !selected.contains(&active) {
                selected.insert(0, active);
                selected.truncate(fallback_count);
            }
        }
        selected.truncate(4);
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
        // A tab shown in a split must never stay hidden inside a collapsed group.
        for id in &selected {
            self.state.ensure_group_expanded_for_tab(*id);
        }
        if self.state.split_tabs(selected, layout).is_some() {
            self.split_selection.clear();
            self.mark_state_dirty();
        }
        cx.notify();
    }

    fn select_workspace(&mut self, id: zen_state::WorkspaceId, cx: &mut Context<Self>) {
        if self.state.active_workspace != id {
            self.close_glance();
        }
        if id == self.state.active_workspace {
            return;
        }
        if let Some(active) = self.state.active_tab {
            self.state
                .workspace_last_active
                .insert(self.state.active_workspace, active);
        }
        let remembered = self
            .state
            .workspace_last_active
            .get(&id)
            .copied()
            .filter(|tab| self.state.tab(*tab).is_some_and(|tab| tab.workspace == id));
        self.state.select_workspace(id);
        self.mark_state_dirty();
        if let Some(remembered) = remembered {
            self.state.active_tab = Some(remembered);
        }
        if self.state.active_tab.is_none() {
            self.new_tab("about:blank", false, cx);
        }
        if let Some(active) = self.state.active_tab {
            self.select_tab(active, cx);
        }
        cx.notify();
    }

    fn unsplit_active(&mut self, cx: &mut Context<Self>) {
        self.visibility_epoch += 1;
        if let Some(active) = self.state.active_tab
            && let Some(group) = self.state.split_for_tab(active).cloned()
        {
            self.state.unsplit(&group.id);
            self.mark_state_dirty();
            self.status.clear();
        }
        cx.notify();
    }

    fn warning_strip_height(&self) -> f32 {
        if self.warning_expanded {
            let context_extra = if self.profile.context_name().is_some() {
                if self.viewport_width < 520.0 {
                    42.0
                } else {
                    28.0
                }
            } else {
                0.0
            };
            if self.viewport_width < 520.0 {
                if self.profile.state_read_only {
                    178.0 + context_extra
                } else {
                    150.0 + context_extra
                }
            } else if self.profile.state_read_only {
                104.0 + context_extra
            } else {
                84.0 + context_extra
            }
        } else if self.viewport_width < 520.0 {
            48.0
        } else {
            WARNING_STRIP_HEIGHT
        }
    }

    fn security_warning_text(&self, expanded: bool) -> String {
        if !expanded {
            let base = if self.remote_unsafe_allowed {
                "Unsafe preview: unsandboxed content; remote explicitly enabled."
            } else {
                "Unsafe preview: unsandboxed content; local-only."
            };
            let context = if self.profile.context_name().is_some() {
                " Separate profile."
            } else {
                ""
            };
            return if self.profile.state_read_only {
                format!("{base}{context} Read-only: no saves.")
            } else {
                format!("{base}{context}")
            };
        }
        let mut text = if self.remote_unsafe_allowed {
            "Unsafe preview: content processes are not OS-sandboxed; remote network access is enabled only by explicit opt-in. Never enter real passwords or payment data.".to_string()
        } else {
            "Unsafe preview: content processes are not OS-sandboxed; only loopback/local pages load. Restart with ZEN_UNSAFE_ALLOW_REMOTE=1 for deliberate remote testing. Never enter real passwords or payment data.".to_string()
        };
        if self.sandbox_requested {
            text.push_str(" ZEN_ENABLE_SANDBOX was requested, but no OS sandbox could be verified — the posture above is the attested one, not the requested one.");
        }
        if let Some(context) = self.profile.context_name() {
            text.push_str(&format!(" Separate persistent profile prototype '{context}': cookies, site storage, cache, bookmarks, history, settings and session are owned by this independent profile root and are separated at application level from the default profile, but all normal tabs inside this window still share this profile. Because content is unsandboxed, this is neither a security boundary nor per-tab container isolation."));
        }
        if self.profile.state_read_only {
            text.push_str(" This secondary window is read-only: tab, workspace, bookmark, history, settings and session changes made here are not saved, so it cannot overwrite the primary profile. Cookies and site storage in this window are temporary and are discarded after a clean close.");
        }
        if !self.invalid_security_flags.is_empty() {
            text.push_str(" Ignored invalid environment: ");
            text.push_str(&self.invalid_security_flags.join("; "));
            text.push('.');
        }
        text
    }

    fn dialog_width(&self, max_width: f32) -> f32 {
        (self.viewport_width - 32.0).clamp(180.0, max_width)
    }

    fn dialog_max_height(&self) -> f32 {
        (self.viewport_height - 32.0).max(120.0)
    }

    fn deny_stale_permission_for_tab(&mut self, tab: TabId, _current_url: Option<&str>) {
        // A permission prompt belongs to the document that requested it. Any
        // committed navigation (even same-origin) invalidates that document.
        if self
            .permission_request
            .as_ref()
            .is_some_and(|(owner, _, _, _)| *owner == tab)
            && let Some((_, feature, origin, request)) = self.permission_request.take()
        {
            request.deny();
            self.status = format!(
                "Denied stale permission request for {origin}: {feature} after navigation or tab switch"
            );
        }
    }

    fn compact_sidebar_hidden(&self) -> bool {
        matches!(
            self.state.settings.compact,
            CompactMode::HideSidebar | CompactMode::HideBoth
        )
    }

    fn sidebar_layout_visible(&self) -> bool {
        !self.web_fullscreen && !self.compact_sidebar_hidden()
    }

    fn sidebar_overlay_visible(&self) -> bool {
        self.compact_sidebar_hidden() && self.compact_hover && !self.web_fullscreen
    }

    fn compact_edge_visible(&self) -> bool {
        self.compact_sidebar_hidden() && !self.compact_hover && !self.web_fullscreen
    }

    fn set_compact_hover(&mut self, hovered: bool, cx: &mut Context<Self>) {
        self.compact_hover_generation += 1;
        if hovered {
            if !self.compact_hover {
                self.compact_hover = true;
                cx.notify();
            }
            return;
        }
        if !self.compact_hover {
            return;
        }
        // Delayed hide: the overlay stays for about a second after the pointer
        // leaves so small overshoots do not collapse it under the cursor.
        let generation = self.compact_hover_generation;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(1000))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.compact_hover_generation == generation && view.compact_hover {
                    view.compact_hover = false;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn expanded_sidebar_width(&self) -> f32 {
        self.state
            .settings
            .sidebar_width
            .clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH)
    }

    fn adaptive_sidebar_collapsed(&self) -> bool {
        self.viewport_width < 520.0
    }

    fn sidebar_width(&self) -> f32 {
        if self.compact_sidebar_hidden() || self.adaptive_sidebar_collapsed() {
            design::COMPACT_RAIL_WIDTH
        } else {
            self.expanded_sidebar_width()
        }
    }

    fn horizontal_toolbar_visible(&self) -> bool {
        self.state.settings.expanded_toolbar
            && !matches!(
                self.state.settings.compact,
                CompactMode::HideToolbar | CompactMode::HideBoth
            )
            && !self.web_fullscreen
    }

    fn integrated_toolbar_visible(&self) -> bool {
        !self.state.settings.expanded_toolbar
            && self.sidebar_layout_visible()
            && !matches!(
                self.state.settings.compact,
                CompactMode::HideToolbar | CompactMode::HideBoth
            )
            && !self.web_fullscreen
    }

    fn content_origin(&self) -> (f32, f32) {
        let x = if self.sidebar_layout_visible() && !self.state.settings.sidebar_right {
            self.sidebar_width()
        } else {
            0.0
        };
        let mut y = if self.content_unsandboxed {
            self.warning_strip_height()
        } else {
            0.0
        };
        if self.horizontal_toolbar_visible() {
            y += TOOLBAR_HEIGHT;
        } else if self.integrated_toolbar_visible() {
            y += design::SINGLE_TOOLBAR_HEIGHT + 8.0;
        }
        (x, y)
    }

    fn content_rect(&self, viewport: gpui::Size<gpui::Pixels>) -> (f32, f32, f32, f32) {
        let (x, y) = self.content_origin();
        let sidebar = if self.sidebar_layout_visible() {
            self.sidebar_width()
        } else {
            0.0
        };
        let width = (f32::from(viewport.width) - sidebar).max(1.0);
        let height = (f32::from(viewport.height) - y).max(1.0);
        (x, y, width, height)
    }

    fn track_modifier_key(&mut self, key: &gpui::Keystroke, down: bool) {
        match key.key.as_str() {
            "shift" => self.keyboard_shift_pressed = down,
            "control" => self.keyboard_control_pressed = down,
            "alt" => self.keyboard_alt_pressed = down,
            _ => {
                self.keyboard_shift_pressed = key.modifiers.shift;
                self.keyboard_control_pressed = key.modifiers.control;
                self.keyboard_alt_pressed = key.modifiers.alt;
            }
        }
    }

    fn modifier_key(key: &gpui::Keystroke) -> bool {
        matches!(key.key.as_str(), "shift" | "control" | "alt")
    }

    fn forward_key(&mut self, key: &gpui::Keystroke, down: bool) {
        self.track_modifier_key(key, down);
        let Some(target) = keyboard_input_target(self._glance, self.state.active_tab) else {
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
            engine.input(target, servo::InputEvent::Keyboard(event));
            self.wake_engine();
        }
    }

    fn resize_engine_content(&mut self, width: f32, height: f32, panes: &[Pane], scale: f32) {
        let physical = (
            (width * scale).round().max(1.0) as u32,
            (height * scale).round().max(1.0) as u32,
        );
        self.content_size = physical;
        let scale_key = (scale * 1000.0).round() as u32;
        let header_height = 0.0;
        if let Some(engine) = &self.engine {
            // Visibility must be restored before resizing: Servo can drop or ignore
            // a resize sent while a webview is still hidden, and caching that size
            // here would otherwise leave a newly split tab permanently blank.
            for tab in &self.state.tabs {
                let visible = panes.iter().any(|pane| pane.tab == tab.id);
                if self.pane_visibility.get(&tab.id) != Some(&visible) {
                    self.pane_visibility.insert(tab.id, visible);
                    engine.set_visible(tab.id, visible);
                }
                if !visible {
                    let hidden_key = (1, 1, scale_key);
                    if self.pane_sizes.get(&tab.id) != Some(&hidden_key) {
                        self.pane_sizes.insert(tab.id, hidden_key);
                        engine.resize(tab.id, dpi::PhysicalSize::new(1, 1));
                    }
                }
            }
            for pane in panes {
                let size = (
                    (pane.width * scale).round().max(1.0) as u32,
                    ((pane.height - header_height).max(1.0) * scale)
                        .round()
                        .max(1.0) as u32,
                );
                let key = (size.0, size.1, scale_key);
                if self.pane_sizes.get(&pane.tab) != Some(&key) {
                    self.pane_sizes.insert(pane.tab, key);
                    engine.resize(pane.tab, dpi::PhysicalSize::new(size.0, size.1));
                    engine.set_scale(pane.tab, scale);
                }
            }
            self.wake_engine();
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
        if x < 0.0 || y < 0.0 {
            return None;
        }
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

    fn tint(base: gpui::Hsla, tint: gpui::Hsla, amount: f32) -> gpui::Hsla {
        let b: gpui::Rgba = base.into();
        let t: gpui::Rgba = tint.into();
        gpui::Rgba {
            r: b.r + (t.r - b.r) * amount,
            g: b.g + (t.g - b.g) * amount,
            b: b.b + (t.b - b.b) * amount,
            a: 1.0,
        }
        .into()
    }

    fn color_from_hex(value: &str, fallback: gpui::Hsla) -> gpui::Hsla {
        let hex = value.trim().trim_start_matches('#');
        if hex.len() == 6
            && let Ok(value) = u32::from_str_radix(hex, 16)
        {
            return gpui::rgb(value).into();
        }
        fallback
    }

    fn workspace_icon(index: usize) -> IconName {
        match index % 6 {
            0 => IconName::Folder,
            1 => IconName::Layers,
            2 => IconName::Rocket,
            3 => IconName::BookOpen,
            4 => IconName::Code,
            _ => IconName::House,
        }
    }

    fn workspace_icon_named(icon: &str) -> IconName {
        match icon {
            "layers" => IconName::Layers,
            "rocket" => IconName::Rocket,
            "book" => IconName::BookOpen,
            "code" => IconName::Code,
            "home" => IconName::House,
            "star" => IconName::Star,
            "briefcase" => IconName::Folder,
            _ => IconName::Folder,
        }
    }

    fn tab_icon(&self, tab: &Tab, muted: gpui::Hsla) -> gpui::AnyElement {
        if matches!(tab.load, Some(LoadState::Loading)) {
            return Spinner::new(("tab-loading", uuid_key(&tab.id.0)))
                .size(IconSize::Sm)
                .color(muted)
                .into_any_element();
        }
        if tab.muted {
            return Icon::new(IconName::VolumeX)
                .size(IconSize::Sm)
                .color(muted)
                .into_any_element();
        }
        if let Some(favicon) = self.favicon_cache.get(&tab.id) {
            return img(ImageSource::Render(favicon.clone()))
                .size(px(16.0))
                .rounded_sm()
                .into_any_element();
        }
        Icon::new(IconName::Globe)
            .size(IconSize::Sm)
            .color(muted)
            .into_any_element()
    }

    fn render_group_header(
        &mut self,
        group: &TabGroup,
        member_count: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let owner = cx.entity_id();
        let group_id = group.id.clone();
        let collapsed = group.collapsed;
        let toggle_id = group.id.clone();
        let ungroup_id = group.id.clone();
        div()
            .id(("tab-group", string_key(&group_id)))
            .role(gpui::Role::Button)
            .aria_label(format!(
                "{} group, {member_count} tabs, {}",
                group.name,
                if collapsed { "collapsed" } else { "expanded" }
            ))
            .aria_expanded(!collapsed)
            .tab_index(0)
            .focus_visible(|el| el.bg(colors.hover))
            .group("tab-group-header")
            .flex()
            .items_center()
            .gap_2()
            .rounded_md()
            .px_2()
            .h(px(28.0))
            .mt_1()
            .hover(|el| el.bg(colors.hover.opacity(0.5)))
            .drag_over::<BrowserTabDrag>(move |style, drag, _, _| {
                if drag.owner == owner {
                    style.border_color(colors.accent)
                } else {
                    style
                }
            })
            .on_drop(cx.listener({
                let group_id = group_id.clone();
                move |this, drag: &BrowserTabDrag, _, cx| {
                    if drag.owner == owner {
                        if this.state.assign_tab_to_group(drag.tab, &group_id) {
                            this.mark_state_dirty();
                            this.status = "Tab added to group".into();
                        } else {
                            this.status =
                                "Only unpinned tabs from this workspace can join a group".into();
                        }
                        cx.notify();
                    }
                }
            }))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.state.toggle_group_collapsed(&toggle_id);
                this.mark_state_dirty();
                cx.notify();
            }))
            .child(
                Icon::new(if collapsed {
                    IconName::ChevronRight
                } else {
                    IconName::ChevronDown
                })
                .size(IconSize::Xs)
                .color(colors.fg_muted),
            )
            .child(
                Icon::new(IconName::Folder)
                    .size(IconSize::Sm)
                    .color(colors.accent),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .text_sm()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(colors.fg)
                    .child(group.name.clone()),
            )
            .child(
                div()
                    .min_w(px(20.0))
                    .h(px(18.0))
                    .px_1()
                    .rounded_md()
                    .bg(colors.overlay)
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(colors.fg_muted)
                    .child(format!("{member_count}")),
            )
            .child(
                div()
                    .invisible()
                    .group_hover("tab-group-header", |el| el.visible())
                    .child(
                        Self::button(
                            ("ungroup", string_key(&group_id)),
                            IconName::X,
                            "Ungroup (tabs stay open)",
                            false,
                            cx.listener(move |this, _, _, cx| {
                                if this.state.ungroup(&ungroup_id) {
                                    this.status = "Group dissolved; tabs kept open".into();
                                    this.mark_state_dirty();
                                }
                                cx.notify();
                            }),
                        )
                        .size(ControlSize::Sm),
                    ),
            )
    }

    fn render_tab_row(
        &mut self,
        tab: &Tab,
        compact_row: bool,
        icon_only: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let owner = cx.entity_id();
        let id = tab.id;
        let active = self.state.active_tab == Some(id);
        let split_selected = self.split_selection.contains(&id);
        let title = tab.display_title().to_string();
        let subtitle = display_url_host(&tab.url);
        let pinned = tab.pinned;
        let essential = tab.essential;
        let icon = self.tab_icon(tab, colors.fg_muted);
        div()
            .id(("tab", uuid_key(&id.0)))
            .role(gpui::Role::Tab)
            .aria_label(format!("{title} — {subtitle}"))
            .aria_selected(active)
            .tab_index(0)
            .focus_visible(|el| el.bg(colors.hover))
            .group("tab-row")
            .flex()
            .items_center()
            .gap_2()
            .rounded(px(design::CHROME_RADIUS))
            .px_2()
            .h(px(if compact_row {
                design::PINNED_ROW_HEIGHT
            } else if icon_only {
                36.0
            } else {
                design::TAB_ROW_HEIGHT
            }))
            .bg(if active {
                colors.active
            } else if split_selected {
                colors.accent.opacity(0.10)
            } else {
                gpui::transparent_black()
            })
            .hover(|el| el.bg(colors.hover.opacity(0.62)))
            .border_1()
            .border_color(if split_selected {
                colors.accent.opacity(0.34)
            } else {
                gpui::transparent_black()
            })
            .on_drag(BrowserTabDrag { owner, tab: id }, {
                let ghost_title = title.clone();
                move |_, _, _, cx| DragGhost::new(ghost_title.clone().into(), None, cx)
            })
            .drag_over::<BrowserTabDrag>(move |style, drag, _, _| {
                if drag.owner == owner {
                    style.border_color(colors.accent)
                } else {
                    style
                }
            })
            .on_drop(cx.listener(move |this, drag: &BrowserTabDrag, _, cx| {
                if drag.owner == owner && drag.tab != id {
                    this.state.move_tab_before(drag.tab, id);
                    this.mark_state_dirty();
                    cx.notify();
                }
            }))
            .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                if event.modifiers().shift {
                    if this.split_selection.contains(&id) {
                        this.split_selection.retain(|item| *item != id);
                    } else if this.split_selection.len() < 4 {
                        this.split_selection.push(id);
                    }
                } else {
                    this.split_selection.clear();
                    this.select_tab(id, cx);
                }
                cx.notify();
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, _, cx| {
                    this.tab_menu = Some(TabMenuState {
                        tab: id,
                        x: f32::from(event.position.x),
                        y: f32::from(event.position.y),
                    });
                    this.show_menu = false;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .size(px(18.0))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(icon),
            )
            .when(!icon_only, |el| {
                el.child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .justify_center()
                    .child(
                        div()
                            .text_sm()
                            .whitespace_nowrap()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_color(if active { colors.fg } else { colors.fg_muted })
                            .child(title),
                    )
                    .when(!compact_row, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .text_color(colors.fg_subtle)
                                .child(subtitle),
                        )
                    }),
                )
            })
            .when(tab.lifecycle == TabLifecycle::Suspended, |el| {
                el.child(
                    Icon::new(IconName::Moon)
                        .size(IconSize::Xs)
                        .color(colors.fg_muted),
                )
            })
            .when(essential, |el| {
                el.child(
                    Icon::new(IconName::Sparkles)
                        .size(IconSize::Xs)
                        .color(colors.fg_muted),
                )
            })
            .when(pinned && !essential, |el| {
                el.child(
                    Icon::new(IconName::Pin)
                        .size(IconSize::Xs)
                        .color(colors.fg_muted),
                )
            })
            .child(
                div()
                    .invisible()
                    .group_hover("tab-row", |el| el.visible())
                    .flex()
                    .items_center()
                    .gap_1()
                    // Row activation happens on mouse-down; without this the press
                    // that clicks a row control activates the tab first and every
                    // control acts on the wrong tab state.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    // Manual sleep is offered for background tabs even when
                    // auto-hibernation is off: the same safety probe runs and
                    // anything unsafe needs explicit user confirmation.
                    .when(
                        !active
                            && !pinned
                            && !essential
                            && tab.lifecycle != TabLifecycle::Suspended
                            && tab.lifecycle != TabLifecycle::Restoring,
                        |el| {
                            el.child(
                                Self::button(
                                    ("sleep-tab", uuid_key(&id.0)),
                                    IconName::Moon,
                                    "Sleep tab (keeps URL and scroll; unsafe state needs confirmation)",
                                    false,
                                    cx.listener(move |this, _, _, cx| {
                                        this.manual_sleep_tab(id);
                                        cx.notify();
                                    }),
                                )
                                .size(ControlSize::Sm),
                            )
                        },
                    )
                    .child(
                        Self::button(
                            ("close-tab", uuid_key(&id.0)),
                            IconName::X,
                            "Close tab",
                            false,
                            cx.listener(move |this, _, _, cx| {
                                this.close_tab(id, cx);
                                cx.notify();
                            }),
                        )
                        .size(ControlSize::Sm),
                    ),
            )
    }

    fn render_address_input(
        &self,
        security: ConnectionSecurity,
        compact: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let key_entity = cx.entity().downgrade();
        let escape_entity = cx.entity().downgrade();
        let up_entity = cx.entity().downgrade();
        let down_entity = cx.entity().downgrade();
        div()
            .capture_key_down(move |event, window, app| {
                let key = event.keystroke.key.as_str();
                let delta = match key {
                    "up" => -1,
                    "down" => 1,
                    _ => 0,
                };
                if key == "escape" {
                    if let Some(entity) = key_entity.upgrade() {
                        entity.update(app, |this, cx| {
                            this.handle_escape_key(window, cx);
                        });
                    }
                    window.prevent_default();
                    app.stop_propagation();
                } else if delta != 0 {
                    if let Some(entity) = key_entity.upgrade() {
                        entity.update(app, |this, cx| {
                            this.step_address_selection(delta, window, cx)
                        });
                    }
                    window.prevent_default();
                    app.stop_propagation();
                }
            })
            .capture_action(move |_: &ely_core::forms::Up, window, app| {
                if let Some(entity) = up_entity.upgrade() {
                    entity.update(app, |this, cx| this.step_address_selection(-1, window, cx));
                }
                app.stop_propagation();
            })
            .capture_action(move |_: &ely_core::forms::Cancel, window, app| {
                if let Some(entity) = escape_entity.upgrade() {
                    entity.update(app, |this, cx| {
                        this.handle_escape_key(window, cx);
                    });
                }
                window.prevent_default();
                app.stop_propagation();
            })
            .capture_action(move |_: &ely_core::forms::Down, window, app| {
                if let Some(entity) = down_entity.upgrade() {
                    entity.update(app, |this, cx| this.step_address_selection(1, window, cx));
                }
                app.stop_propagation();
            })
            .child(
                Input::new(&self.address)
                    .size(if compact {
                        ControlSize::Md
                    } else {
                        ControlSize::Lg
                    })
                    .prefix(Icon::new(security_icon(security)).size(IconSize::Sm).color(
                        match security {
                            ConnectionSecurity::HttpsUnknown => colors.fg_muted,
                            ConnectionSecurity::HttpInsecure => colors.warning,
                            ConnectionSecurity::HttpLoopback => colors.fg_muted,
                            ConnectionSecurity::NonNetwork => colors.fg_muted,
                        },
                    ))
                    .clearable(),
            )
    }

    fn render_horizontal_toolbar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let width = if self.sidebar_layout_visible() {
            self.expanded_sidebar_width()
        } else {
            76.0
        };
        let (can_back, can_forward, loading) = self
            .state
            .active_tab
            .map(|active| {
                let (back, forward) = self
                    .navigation_history
                    .get(&active)
                    .map(|(entries, current)| (*current > 0, *current + 1 < entries.len()))
                    .unwrap_or((false, false));
                let loading = self
                    .state
                    .tab(active)
                    .is_some_and(|tab| matches!(tab.load, Some(LoadState::Loading)));
                (back, forward, loading)
            })
            .unwrap_or((false, false, false));
        let security = self
            .state
            .active_tab()
            .map(|tab| connection_security(&tab.url))
            .unwrap_or(ConnectionSecurity::NonNetwork);
        div()
            .id("browser-horizontal-toolbar")
            .h(px(TOOLBAR_HEIGHT))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .border_b_1()
            .border_color(colors.border)
            .bg(colors.sunken)
            .child(
                div()
                    .w(px(width))
                    .h_full()
                    .px_1()
                    .flex()
                    .items_center()
                    .gap_1()
                    .child(
                        Self::button(
                            "browser-menu",
                            IconName::Ellipsis,
                            "Settings and browser menu",
                            false,
                            cx.listener(|this, _, _, cx| {
                                this.show_menu = !this.show_menu;
                                this.tab_menu = None;
                                cx.notify();
                            }),
                        )
                        .size(ControlSize::Lg),
                    )
                    .child(
                        Self::button(
                            "toggle-compact",
                            IconName::PanelLeft,
                            "Compact mode (Ctrl+S)",
                            matches!(self.state.settings.compact, CompactMode::HideBoth),
                            cx.listener(|this, _, _, cx| this.toggle_compact(cx)),
                        )
                        .size(ControlSize::Lg),
                    ),
            )
            .child(
                Self::button(
                    "toolbar-back",
                    IconName::ArrowLeft,
                    "Back",
                    !can_back,
                    cx.listener(|this, _, _, cx| {
                        this.navigate_active_history(true);
                        cx.notify();
                    }),
                )
                .size(ControlSize::Lg),
            )
            .child(
                Self::button(
                    "toolbar-forward",
                    IconName::ArrowRight,
                    "Forward",
                    !can_forward,
                    cx.listener(|this, _, _, cx| {
                        this.navigate_active_history(false);
                        cx.notify();
                    }),
                )
                .size(ControlSize::Lg),
            )
            .child(
                Self::button(
                    "toolbar-reload-stop",
                    if loading {
                        IconName::X
                    } else {
                        IconName::RotateCw
                    },
                    if loading { "Stop" } else { "Reload" },
                    false,
                    cx.listener(move |this, _, _, cx| {
                        if loading {
                            this.active_engine_call(|engine, id| {
                                engine.stop(id);
                            });
                        } else {
                            this.reload_active_engine_tab();
                        }
                        cx.notify();
                    }),
                )
                .size(ControlSize::Lg),
            )
            .child(
                div()
                    .w(px(10.0))
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .px_1()
                    .child(self.render_address_input(security, true, cx)),
            )
            .child(
                div()
                    .w(px(10.0))
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    }),
            )
            .child(
                Self::button(
                    "toolbar-bookmark",
                    IconName::Star,
                    "Bookmark page (Ctrl+D)",
                    false,
                    cx.listener(|this, _, _, cx| {
                        if let Some(active) = this.state.active_tab {
                            this.open_bookmark_editor_for_tab(active, cx);
                        }
                    }),
                )
                .size(ControlSize::Md),
            )
            .child(
                Self::button(
                    "toolbar-downloads",
                    IconName::Download,
                    "Downloads (Ctrl+Shift+Y)",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.show_downloads = !this.show_downloads;
                        this.show_history = false;
                        this.show_bookmarks = false;
                        cx.notify();
                    }),
                )
                .size(ControlSize::Md),
            )
            .child(
                Self::button(
                    "toolbar-settings",
                    IconName::Settings,
                    "Settings (Ctrl+,)",
                    false,
                    cx.listener(|this, _, _, cx| {
                        this.show_settings = true;
                        cx.notify();
                    }),
                )
                .size(ControlSize::Md),
            )
            .child(
                Self::button(
                    "window-minimize",
                    IconName::Minus,
                    "Minimize window",
                    false,
                    cx.listener(|_, _, window, _| window.minimize_window()),
                )
                .size(ControlSize::Md),
            )
            .child(
                Self::button(
                    "window-zoom",
                    IconName::Square,
                    "Maximize or restore window",
                    false,
                    cx.listener(|_, _, window, _| window.zoom_window()),
                )
                .size(ControlSize::Md),
            )
            .child(
                Self::button(
                    "window-close",
                    IconName::X,
                    "Close window",
                    false,
                    cx.listener(|_, _, window, _| window.remove_window()),
                )
                .size(ControlSize::Md),
            )
    }

    fn render_integrated_toolbar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let security = self
            .state
            .active_tab()
            .map(|tab| connection_security(&tab.url))
            .unwrap_or(ConnectionSecurity::NonNetwork);
        let workspace_color = self
            .state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == self.state.active_workspace)
            .map(|workspace| Self::color_from_hex(&workspace.color, colors.accent))
            .unwrap_or(colors.accent);
        let viewport_w = f32::from(window.viewport_size().width);
        let toolbar_w = if self.sidebar_layout_visible() {
            viewport_w - self.sidebar_width()
        } else {
            viewport_w
        };
        let show_integrated_actions = toolbar_w >= 420.0;
        div()
            .id("integrated-toolbar")
            .h(px(design::SINGLE_TOOLBAR_HEIGHT + 8.0))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .bg(Self::tint(colors.surface, workspace_color, 0.06))
            .border_b_1()
            .border_color(colors.border.opacity(0.34))
            .child(
                div()
                    .w(px(if show_integrated_actions { 24.0 } else { 4.0 }))
                    .h_full()
                    .on_mouse_down(MouseButton::Left, |_, window, _| {
                        window.start_window_move();
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .max_w(px(860.0))
                    .child(self.render_address_input(security, false, cx)),
            )
            .when(show_integrated_actions, |el| {
                el.child(
                    Self::button(
                        "integrated-bookmark",
                        IconName::Star,
                        "Bookmark page (Ctrl+D)",
                        false,
                        cx.listener(|this, _, _, cx| {
                            if let Some(active) = this.state.active_tab {
                                this.open_bookmark_editor_for_tab(active, cx);
                            }
                        }),
                    )
                    .size(ControlSize::Md),
                )
            })
            .when(show_integrated_actions, |el| {
                el.child(
                    Self::button(
                        "integrated-downloads",
                        IconName::Download,
                        "Downloads (Ctrl+Shift+Y)",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.show_downloads = !this.show_downloads;
                            this.show_history = false;
                            this.show_bookmarks = false;
                            cx.notify();
                        }),
                    )
                    .size(ControlSize::Md),
                )
            })
            .when(show_integrated_actions, |el| {
                el.child(
                    Self::button(
                        "integrated-settings",
                        IconName::Settings,
                        "Settings (Ctrl+,)",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.show_settings = true;
                            cx.notify();
                        }),
                    )
                    .size(ControlSize::Md),
                )
            })
            .when(show_integrated_actions, |el| {
                el.child(
                    Self::button(
                        "integrated-window-minimize",
                        IconName::Minus,
                        "Minimize window",
                        false,
                        cx.listener(|_, _, window, _| window.minimize_window()),
                    )
                    .size(ControlSize::Md),
                )
            })
            .when(show_integrated_actions, |el| {
                el.child(
                    Self::button(
                        "integrated-window-zoom",
                        IconName::Square,
                        "Maximize or restore window",
                        false,
                        cx.listener(|_, _, window, _| window.zoom_window()),
                    )
                    .size(ControlSize::Md),
                )
            })
            .child(
                Self::button(
                    "integrated-window-close",
                    IconName::X,
                    "Close window",
                    false,
                    cx.listener(|_, _, window, _| window.remove_window()),
                )
                .size(ControlSize::Md),
            )
    }

    fn render_sidebar(
        &mut self,
        _window: &mut Window,
        force_expanded: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let sidebar_owner = cx.entity_id();
        let collapsed =
            (self.compact_sidebar_hidden() || self.adaptive_sidebar_collapsed()) && !force_expanded;
        let toolbar_overlay_revealed =
            force_expanded && matches!(self.state.settings.compact, CompactMode::HideBoth);
        let width = if collapsed {
            design::COMPACT_RAIL_WIDTH
        } else {
            self.expanded_sidebar_width()
        };
        let (active_url, loading) = self
            .state
            .active_tab()
            .map(|tab| {
                (
                    tab.url.clone(),
                    matches!(tab.load, Some(LoadState::Loading)),
                )
            })
            .unwrap_or_default();
        let (can_back, can_forward) = self
            .state
            .active_tab
            .and_then(|active| self.navigation_history.get(&active))
            .map(|(entries, current)| (*current > 0, *current + 1 < entries.len()))
            .unwrap_or((false, false));
        let workspace_index = self
            .state
            .workspaces
            .iter()
            .position(|workspace| workspace.id == self.state.active_workspace)
            .unwrap_or(0);
        let active_workspace = self
            .state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == self.state.active_workspace)
            .cloned();
        let workspace_color = active_workspace
            .as_ref()
            .map_or(colors.accent, |workspace| {
                Self::color_from_hex(&workspace.color, colors.accent)
            });
        let workspace_name = active_workspace
            .as_ref()
            .map(|workspace| workspace.name.clone())
            .unwrap_or_else(|| "Space".into());
        let tabs = self
            .state
            .ordered_workspace_tabs(self.state.active_workspace)
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        let essential_tabs = tabs
            .iter()
            .filter(|tab| tab.essential)
            .cloned()
            .collect::<Vec<_>>();
        let pinned_tabs = tabs
            .iter()
            .filter(|tab| tab.pinned && !tab.essential)
            .cloned()
            .collect::<Vec<_>>();
        let normal_tabs = tabs
            .iter()
            .filter(|tab| !tab.pinned && !tab.essential)
            .cloned()
            .collect::<Vec<_>>();

        let essential_tiles: Vec<_> = essential_tabs
            .iter()
            .map(|tab| {
                let id = tab.id;
                let active = self.state.active_tab == Some(id);
                let icon = self.tab_icon(tab, colors.fg_muted);
                let ghost_title = tab.display_title().to_string();
                let split_selected = self.split_selection.contains(&id);
                div()
                    .id(("essential-tile", uuid_key(&id.0)))
                    .role(gpui::Role::Tab)
                    .aria_label(format!("Essential tab {ghost_title}"))
                    .aria_selected(active)
                    .tab_index(0)
                    .focus_visible(|el| el.bg(colors.hover))
                    .group("essential-tile")
                    .size(px(46.0))
                    .rounded(px(design::CONTROL_RADIUS))
                    .border_1()
                    .border_color(if split_selected {
                        colors.accent.opacity(0.7)
                    } else if active {
                        colors.border_strong
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if active {
                        colors.active
                    } else {
                        colors.surface.opacity(0.6)
                    })
                    .hover(|el| el.bg(colors.hover))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_drag(
                        BrowserTabDrag {
                            owner: sidebar_owner,
                            tab: id,
                        },
                        move |_, _, _, cx| DragGhost::new(ghost_title.clone().into(), None, cx),
                    )
                    .drag_over::<BrowserTabDrag>(move |style, drag, _, _| {
                        if drag.owner == sidebar_owner {
                            style.border_color(colors.accent)
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener(move |this, drag: &BrowserTabDrag, _, cx| {
                        if drag.owner == sidebar_owner && drag.tab != id {
                            this.state.move_tab_before(drag.tab, id);
                            this.mark_state_dirty();
                            cx.notify();
                        }
                    }))
                    .on_click(cx.listener(move |this, event: &ClickEvent, _, cx| {
                        if event.modifiers().shift {
                            if this.split_selection.contains(&id) {
                                this.split_selection.retain(|item| *item != id);
                            } else if this.split_selection.len() < 4 {
                                this.split_selection.push(id);
                            }
                        } else {
                            this.split_selection.clear();
                            this.select_tab(id, cx);
                        }
                        cx.notify();
                    }))
                    .child(div().size(px(20.0)).child(icon))
                    .child(
                        div()
                            .invisible()
                            .group_hover("essential-tile", |el| el.visible())
                            .absolute()
                            .top(px(-4.0))
                            .right(px(-4.0))
                            .child(
                                Self::button(
                                    ("close-essential", uuid_key(&id.0)),
                                    IconName::X,
                                    "Close tab",
                                    false,
                                    cx.listener(move |this, _, _, cx| {
                                        this.close_tab(id, cx);
                                        cx.notify();
                                    }),
                                )
                                .size(ControlSize::Sm),
                            ),
                    )
                    .into_any_element()
            })
            .collect();
        let mut pinned_elements = Vec::new();
        for tab in pinned_tabs {
            pinned_elements.push(
                self.render_tab_row(&tab, true, collapsed, cx)
                    .into_any_element(),
            );
        }
        let mut tab_elements = Vec::new();
        // Grouped rendering: when the first member of a group is reached, the header and
        // all of its members render as one contiguous block; ungrouped tabs keep position.
        let mut rendered_groups: HashSet<String> = HashSet::new();
        let visible_split: HashSet<TabId> = self.visible_tabs();
        for tab in &normal_tabs {
            if let Some(group_id) = tab.group.clone() {
                if rendered_groups.contains(&group_id) {
                    continue;
                }
                rendered_groups.insert(group_id.clone());
                let Some(group) = self
                    .state
                    .tab_groups
                    .iter()
                    .find(|group| group.id == group_id)
                    .cloned()
                else {
                    tab_elements.push(
                        self.render_tab_row(tab, false, collapsed, cx)
                            .into_any_element(),
                    );
                    continue;
                };
                let members: Vec<Tab> = normal_tabs
                    .iter()
                    .filter(|member| member.group.as_deref() == Some(group_id.as_str()))
                    .cloned()
                    .collect();
                tab_elements.push(
                    self.render_group_header(&group, members.len(), cx)
                        .into_any_element(),
                );
                for member in members {
                    // Defense in depth: active or split-visible members must never be
                    // hidden even if the group is collapsed.
                    let must_show = self.state.active_tab == Some(member.id)
                        || visible_split.contains(&member.id);
                    if group.collapsed && !must_show {
                        continue;
                    }
                    let row = self
                        .render_tab_row(&member, false, collapsed, cx)
                        .into_any_element();
                    tab_elements.push(div().pl_4().child(row).into_any_element());
                }
                continue;
            }
            tab_elements.push(
                self.render_tab_row(tab, false, collapsed, cx)
                    .into_any_element(),
            );
        }
        let workspaces = self
            .state
            .workspaces
            .iter()
            .map(|workspace| {
                let active = workspace.id == self.state.active_workspace;
                let color = Self::color_from_hex(&workspace.color, colors.accent);
                div()
                    .id(("workspace", uuid_key(&workspace.id.0)))
                    .role(gpui::Role::Tab)
                    .aria_label(format!(
                        "Workspace {}{}",
                        workspace.name,
                        if active { ", active" } else { "" }
                    ))
                    .aria_selected(active)
                    .tab_index(0)
                    .focus_visible(|el| el.bg(colors.hover))
                    .size(px(22.0))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .drag_over::<BrowserTabDrag>(move |style, drag, _, _| {
                        if drag.owner == sidebar_owner {
                            style.border_color(colors.accent)
                        } else {
                            style
                        }
                    })
                    .on_drop(cx.listener({
                        let workspace_id = workspace.id;
                        move |this, drag: &BrowserTabDrag, _, cx| {
                            if drag.owner == sidebar_owner {
                                this.state.move_tab_to_workspace(drag.tab, workspace_id);
                                this.mark_state_dirty();
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener({
                        let id = workspace.id;
                        move |this, _, _, cx| {
                            this.select_workspace(id, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener({
                            let id = workspace.id;
                            move |this, event: &MouseDownEvent, _, cx| {
                                this.workspace_menu = Some(WorkspaceMenuState {
                                    workspace: id,
                                    x: f32::from(event.position.x),
                                    y: f32::from(event.position.y),
                                });
                                this.show_menu = false;
                                this.tab_menu = None;
                                cx.notify();
                            }
                        }),
                    )
                    .child(
                        div()
                            .size(px(if active { 10.0 } else { 8.0 }))
                            .rounded_full()
                            .bg(if active {
                                color
                            } else {
                                colors.fg_muted.opacity(0.55)
                            }),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();

        div()
            .id("browser-sidebar")
            .w(px(width))
            .overflow_hidden()
            .h_full()
            .flex()
            .flex_col()
            .bg(Self::tint(colors.sunken, workspace_color, 0.045))
            .when(!self.state.settings.sidebar_right, |el| {
                el.border_r_1().border_color(colors.border.opacity(0.45))
            })
            .when(self.state.settings.sidebar_right, |el| {
                el.border_l_1().border_color(colors.border.opacity(0.45))
            })
            .on_hover(cx.listener(|this, hovered, _, cx| {
                this.set_compact_hover(*hovered, cx);
            }))
            .when(
                !self.horizontal_toolbar_visible() && !collapsed && !toolbar_overlay_revealed,
                |el| {
                    el.child(
                        div()
                            .px_2()
                            .pb_2()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .h(px(design::SINGLE_TOOLBAR_HEIGHT))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Self::button(
                                            "sidebar-browser-menu",
                                            IconName::Ellipsis,
                                            "Settings and browser menu",
                                            false,
                                            cx.listener(|this, _, _, cx| {
                                                this.show_menu = !this.show_menu;
                                                this.tab_menu = None;
                                                cx.notify();
                                            }),
                                        )
                                        .size(ControlSize::Sm),
                                    )
                                    .child(
                                        Self::button(
                                            "sidebar-back",
                                            IconName::ArrowLeft,
                                            "Back",
                                            !can_back,
                                            cx.listener(|this, _, _, cx| {
                                                this.navigate_active_history(true);
                                                cx.notify();
                                            }),
                                        )
                                        .size(ControlSize::Sm),
                                    )
                                    .child(
                                        Self::button(
                                            "sidebar-forward",
                                            IconName::ArrowRight,
                                            "Forward",
                                            !can_forward,
                                            cx.listener(|this, _, _, cx| {
                                                this.navigate_active_history(false);
                                                cx.notify();
                                            }),
                                        )
                                        .size(ControlSize::Sm),
                                    )
                                    .child(
                                        Self::button(
                                            "sidebar-reload-stop",
                                            if loading {
                                                IconName::X
                                            } else {
                                                IconName::RotateCw
                                            },
                                            if loading { "Stop" } else { "Reload" },
                                            false,
                                            cx.listener(move |this, _, _, cx| {
                                                if loading {
                                                    this.active_engine_call(|engine, id| {
                                                        engine.stop(id);
                                                    });
                                                } else {
                                                    this.reload_active_engine_tab();
                                                }
                                                cx.notify();
                                            }),
                                        )
                                        .size(ControlSize::Sm),
                                    )
                                    .child(div().flex_1()),
                            )
                            .child(
                                div()
                                    .h(px(30.0))
                                    .px_2()
                                    .rounded(px(design::CONTROL_RADIUS))
                                    .border_1()
                                    .border_color(colors.border.opacity(0.48))
                                    .bg(colors.surface.opacity(0.72))
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        Icon::new(security_icon(connection_security(&active_url)))
                                            .size(IconSize::Sm)
                                            .color(colors.fg_muted),
                                    )
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .text_xs()
                                            .text_color(colors.fg_muted)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(display_url_host(&active_url)),
                                    ),
                            ),
                    )
                },
            )
            .child(
                div().px_2().pb_2().child(div()).child(
                    div()
                        .h(px(32.0))
                        .px_2()
                        .rounded_md()
                        .border_1()
                        .border_color(gpui::transparent_black())
                        .hover(|el| el.bg(colors.hover.opacity(0.62)))
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            Icon::new(
                                active_workspace
                                    .as_ref()
                                    .map(|workspace| Self::workspace_icon_named(&workspace.icon))
                                    .unwrap_or_else(|| Self::workspace_icon(workspace_index)),
                            )
                            .size(IconSize::Md)
                            .color(workspace_color),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_sm()
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(workspace_name),
                        )
                        .when(self.private, |el| {
                            el.border_color(colors.info).child(
                                div()
                                    .h(px(20.0))
                                    .px_1()
                                    .rounded_sm()
                                    .bg(colors.info.opacity(0.14))
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        Icon::new(IconName::Shield)
                                            .size(IconSize::Xs)
                                            .color(colors.info),
                                    )
                                    .child(
                                        div().text_xs().text_color(colors.info).child("Private"),
                                    ),
                            )
                        }),
                ),
            )
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .id("tab-list")
                    .overflow_scroll()
                    .px_1()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap(px(2.0))
                    .when(!essential_tiles.is_empty(), |el| {
                        el.child(
                            div()
                                .mx_1()
                                .my_1()
                                .flex()
                                .flex_wrap()
                                .gap_2()
                                .children(essential_tiles),
                        )
                    })
                    .child(
                        div()
                            .id("new-tab-row")
                            .role(gpui::Role::Button)
                            .aria_label("New Tab")
                            .tab_index(0)
                            .focus_visible(|el| el.bg(colors.hover.opacity(0.62)))
                            .mx_1()
                            .my_1()
                            .h(px(32.0))
                            .px_2()
                            .rounded_md()
                            .flex()
                            .items_center()
                            .gap_2()
                            .text_sm()
                            .text_color(colors.fg_muted)
                            .hover(|el| el.bg(colors.hover.opacity(0.62)).text_color(colors.fg))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.new_tab_and_focus_address(window, cx);
                            }))
                            .child(
                                Icon::new(IconName::Plus)
                                    .size(IconSize::Md)
                                    .color(colors.fg_muted),
                            )
                            .when(!collapsed, |el| el.child("New Tab")),
                    )
                    .child(div().h(px(4.0)))
                    .when(!pinned_elements.is_empty(), |el| {
                        el.children(pinned_elements).child(
                            div().h(px(12.0)).flex().items_center().child(
                                div()
                                    .h(px(1.0))
                                    .flex_1()
                                    .mx_1()
                                    .bg(colors.border.opacity(0.60)),
                            ),
                        )
                    })
                    .children(tab_elements),
            )
            .when(collapsed, |el| {
                el.child(
                    div()
                        .h(px(30.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            Self::button(
                                "compact-sidebar-browser-menu",
                                IconName::Ellipsis,
                                "Settings and browser menu",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.show_menu = !this.show_menu;
                                    this.tab_menu = None;
                                    cx.notify();
                                }),
                            )
                            .size(ControlSize::Md),
                        ),
                )
            })
            .child(
                div().px_2().py_2().flex().flex_col().gap_2().child(
                    div()
                        .h(px(design::WORKSPACE_CONTROL_HEIGHT))
                        .flex()
                        .items_center()
                        .gap_1()
                        .child(
                            Self::button(
                                "sidebar-settings",
                                IconName::Settings,
                                "Settings",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.show_settings = true;
                                    cx.notify();
                                }),
                            )
                            .size(ControlSize::Lg),
                        )
                        .child(div().flex_1())
                        .children(workspaces)
                        .child(div().flex_1())
                        .child(
                            Self::button(
                                "new-workspace",
                                IconName::Plus,
                                "New workspace",
                                false,
                                cx.listener(|this, _, window, cx| {
                                    this.workspace_create_open = true;
                                    this.workspace_create_editing = None;
                                    this.workspace_create_color_index = 0;
                                    this.workspace_create_icon_index = 0;
                                    this.workspace_name_input.update(cx, |input, cx| {
                                        input.set_text("", cx);
                                    });
                                    let input_focus =
                                        this.workspace_name_input.read(cx).focus().clone();
                                    window.focus(&input_focus, cx);
                                    cx.notify();
                                }),
                            )
                            .size(ControlSize::Lg),
                        ),
                ),
            )
            .child(
                div()
                    .id("sidebar-resizer")
                    .when(collapsed, |el| el.invisible())
                    .absolute()
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .when(!self.state.settings.sidebar_right, |el| el.right(px(0.0)))
                    .when(self.state.settings.sidebar_right, |el| el.left(px(0.0)))
                    .w(px(6.0))
                    .cursor(gpui::CursorStyle::ResizeLeftRight)
                    .hover(|el| el.bg(colors.accent.opacity(0.10)))
                    .active(|el| el.bg(colors.accent.opacity(0.18)))
                    .child(
                        div()
                            .absolute()
                            .top(px(0.0))
                            .bottom(px(0.0))
                            .when(!self.state.settings.sidebar_right, |el| el.right(px(0.0)))
                            .when(self.state.settings.sidebar_right, |el| el.left(px(0.0)))
                            .w(px(1.0))
                            .bg(colors.border),
                    )
                    .on_drag(
                        SidebarWidthDrag {
                            owner: sidebar_owner,
                            start_width: width,
                            right_sidebar: self.state.settings.sidebar_right,
                            anchor: Rc::new(Cell::new(None)),
                        },
                        |_, _, _, cx| cx.new(|_| EmptyView),
                    ),
            )
    }

    fn render_pane_header(
        &self,
        pane: &Pane,
        tab: Option<&Tab>,
        is_active: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let tab_id = pane.tab;
        let title = tab
            .map(|tab| tab.display_title().to_string())
            .unwrap_or_else(|| "Missing tab".into());
        div()
            .absolute()
            .top(px(6.0))
            .right(px(6.0))
            .h(px(28.0))
            .pl_2()
            .pr_1()
            .rounded_full()
            .border_1()
            .border_color(if is_active {
                colors.border_strong
            } else {
                colors.border.opacity(0.65)
            })
            .bg(colors.glass)
            .shadow_lg()
            .flex()
            .items_center()
            .gap_1()
            .occlude()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    if this.state.active_tab != Some(tab_id) {
                        this.select_tab(tab_id, cx);
                    }
                }),
            )
            .child(
                div()
                    .w(px(92.0))
                    .text_xs()
                    .whitespace_nowrap()
                    .overflow_hidden()
                    .text_ellipsis()
                    .text_color(if is_active {
                        colors.fg
                    } else {
                        colors.fg_muted
                    })
                    .child(title),
            )
            .child(
                Self::button(
                    ("pane-layout", uuid_key(&tab_id.0)),
                    IconName::LayoutGrid,
                    "Pane layout",
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.pane_layout_menu = if this.pane_layout_menu == Some(tab_id) {
                            None
                        } else {
                            Some(tab_id)
                        };
                        cx.notify();
                    }),
                )
                .size(ControlSize::Sm),
            )
            .child(
                Self::button(
                    ("pane-close", uuid_key(&tab_id.0)),
                    IconName::X,
                    "Close pane tab",
                    false,
                    cx.listener(move |this, _, _, cx| {
                        this.close_tab(tab_id, cx);
                        cx.notify();
                    }),
                )
                .size(ControlSize::Sm),
            )
    }

    fn render_pane_layout_menu_root(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let Some(tab_id) = self.pane_layout_menu else {
            return div().into_any_element();
        };
        // Anchor at the pane header of the owning tab, clamped inside the viewport.
        let viewport_h = self
            .panes
            .iter()
            .map(|pane| pane.y + pane.height)
            .fold(0.0_f32, f32::max);
        let Some(pane) = self.panes.iter().find(|pane| pane.tab == tab_id) else {
            return div().into_any_element();
        };
        let (origin_x, origin_y) = self.content_origin();
        let menu_w = 168.0_f32;
        let menu_h = 132.0_f32;
        let pane_x = pane.x + origin_x;
        let pane_y = pane.y + origin_y;
        let viewport_w = self
            .panes
            .iter()
            .map(|pane| pane.x + pane.width)
            .fold(0.0_f32, f32::max)
            + origin_x;
        let x = clamped_menu_x(pane_x, pane.width, menu_w, viewport_w, origin_x + 4.0);
        let below = pane_y + 36.0;
        let y = if below + menu_h > viewport_h + origin_y {
            (pane_y + pane.height - menu_h - 4.0).max(origin_y + 4.0)
        } else {
            below
        };
        macro_rules! layout_row {
            ($id:literal, $icon:expr, $label:literal, $layout:expr) => {{
                div()
                    .id($id)
                    .h(px(30.0))
                    .px_2()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .hover(|el| el.bg(colors.hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.state.set_split_layout(tab_id, $layout);
                            this.mark_state_dirty();
                            this.pane_layout_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(Icon::new($icon).size(IconSize::Sm).color(colors.fg_muted))
                    .child($label)
            }};
        }
        div()
            .absolute()
            .left(px(x))
            .top(px(y))
            .w(px(menu_w))
            .rounded_md()
            .border_1()
            .border_color(colors.border)
            .bg(colors.overlay)
            .shadow_lg()
            .p_1()
            .flex()
            .flex_col()
            .occlude()
            .child(layout_row!(
                "pane-layout-horizontal",
                IconName::Columns2,
                "Horizontal",
                SplitLayout::Horizontal
            ))
            .child(layout_row!(
                "pane-layout-vertical",
                IconName::Rows2,
                "Vertical",
                SplitLayout::Vertical
            ))
            .child(layout_row!(
                "pane-layout-grid",
                IconName::LayoutGrid,
                "Grid",
                SplitLayout::Grid
            ))
            .child(
                div()
                    .id("pane-layout-close")
                    .h(px(30.0))
                    .px_2()
                    .rounded_md()
                    .flex()
                    .items_center()
                    .gap_2()
                    .text_sm()
                    .hover(|el| el.bg(colors.hover))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            if let Some(group) = this
                                .state
                                .split_for_tab(tab_id)
                                .map(|group| group.id.clone())
                            {
                                this.state.unsplit(&group);
                                this.mark_state_dirty();
                            }
                            this.pane_layout_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(
                        Icon::new(IconName::X)
                            .size(IconSize::Sm)
                            .color(colors.fg_muted),
                    )
                    .child("Close split"),
            )
            .into_any_element()
    }

    fn render_home_surface(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let workspace = self
            .state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == self.state.active_workspace)
            .map(|workspace| workspace.name.clone())
            .unwrap_or_else(|| "Space".into());
        let bookmarks: Vec<_> = self
            .state
            .bookmarks
            .iter()
            .rev()
            .filter(|_| !self.private)
            .take(6)
            .cloned()
            .collect();
        let recent: Vec<_> = self
            .state
            .history
            .iter()
            .rev()
            .filter(|_| !self.private)
            .take(5)
            .cloned()
            .collect();
        let bookmark_rows: Vec<_> = bookmarks
            .iter()
            .map(|bookmark| {
                let url = bookmark.url.clone();
                div()
                    .id(("home-bookmark", string_key(&bookmark.id)))
                    .px_3()
                    .py_2()
                    .rounded(px(design::CONTROL_RADIUS))
                    .border_1()
                    .border_color(colors.border.opacity(0.5))
                    .bg(colors.surface.opacity(0.74))
                    .hover(|el| el.bg(colors.hover.opacity(0.75)))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.navigate_active(&url, cx);
                        }),
                    )
                    .child(div().text_sm().child(bookmark.title.clone()))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child(display_url_host(&bookmark.url)),
                    )
                    .into_any_element()
            })
            .collect();
        let recent_rows: Vec<_> = recent
            .iter()
            .map(|entry| {
                let url = entry.url.clone();
                div()
                    .id(("home-recent", string_key(&entry.url)))
                    .py_1()
                    .text_sm()
                    .text_color(colors.fg_muted)
                    .hover(|el| el.text_color(colors.fg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.navigate_active(&url, cx);
                        }),
                    )
                    .child(if entry.title.trim().is_empty() {
                        entry.url.clone()
                    } else {
                        entry.title.clone()
                    })
                    .into_any_element()
            })
            .collect();
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(560.0))
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_2()
                            .child(div().text_xl().font_weight(gpui::FontWeight::SEMIBOLD).child("New tab"))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(colors.fg_muted)
                                    .child(format!("{workspace} · local-only preview home · Ctrl+L to search or enter an address")),
                            ),
                    )
                    .child(
                        div()
                            .h(px(42.0))
                            .rounded(px(15.0))
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.surface)
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap_2()
                            .child(Icon::new(IconName::Search).size(IconSize::Md).color(colors.fg_muted))
                            .child(div().text_sm().text_color(colors.fg_muted).child("Search locally or type a loopback fixture address"))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                                this.focus_address(window, cx);
                            })),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_4()
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(colors.fg_muted).child("BOOKMARKS"))
                                    .when(bookmark_rows.is_empty(), |el| {
                                        el.child(div().text_sm().text_color(colors.fg_muted).child("No bookmarks yet"))
                                    })
                                    .children(bookmark_rows),
                            )
                            .child(
                                div()
                                    .w(px(210.0))
                                    .flex()
                                    .flex_col()
                                    .gap_2()
                                    .child(div().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(colors.fg_muted).child("RECENT"))
                                    .when(recent_rows.is_empty(), |el| {
                                        el.child(div().text_sm().text_color(colors.fg_muted).child(if self.private { "Private windows do not persist history" } else { "No recent pages" }))
                                    })
                                    .children(recent_rows),
                            ),
                    ),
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
        let (_, _, outer_width, outer_height) = self.content_rect(viewport);
        let margin = if outer_width < 700.0 || outer_height < 520.0 {
            4.0
        } else {
            CONTENT_MARGIN
        };
        let width = (outer_width - margin * 2.0).max(1.0);
        let height = (outer_height - margin * 2.0).max(1.0);
        let mut panes = self.layout_panes(width, height);
        for pane in &mut panes {
            pane.x += margin;
            pane.y += margin;
        }
        self.resize_engine_content(width, height, &panes, window.scale_factor());
        self.panes = panes.clone();
        let active = self.state.active_tab;
        let engine_error = self.engine_error.clone();
        let panes_empty = panes.is_empty();
        let split_meta = active
            .and_then(|active| self.state.split_for_tab(active))
            .map(|group| (group.id.clone(), group.layout, group.ratios.clone()));
        let pane_header_height = 0.0;
        let pane_elements: Vec<_> = panes
            .iter()
            .map(|pane| {
                let image = self.frame_cache.get(&pane.tab).cloned();
                let tab = self.state.tab(pane.tab).cloned();
                let title = tab
                    .as_ref()
                    .map(|tab| tab.display_title().to_string())
                    .unwrap_or_else(|| "Missing tab".into());
                let load = tab.as_ref().and_then(|tab| tab.load.clone());
                let is_home_surface = tab.as_ref().is_some_and(|tab| tab.url == "about:blank");
                let is_active = active == Some(pane.tab);
                let image = image.filter(|_| {
                    !matches!(&load, Some(LoadState::Failed(_) | LoadState::Crashed(_)))
                });
                let body = if is_home_surface {
                    self.render_home_surface(cx).into_any_element()
                } else if let Some(image) = image {
                    div()
                        .size_full()
                        .child(
                            img(ImageSource::Render(image))
                                .id(("web-frame", uuid_key(&pane.tab.0)))
                                .size_full()
                                .object_fit(gpui::ObjectFit::Contain),
                        )
                        .into_any_element()
                } else {
                    {
                        let (icon, heading, detail, tint) = match &load {
                            Some(LoadState::Loading) => (
                                IconName::Globe,
                                format!("Loading {title}"),
                                "The page is being rendered by Servo".to_string(),
                                colors.info,
                            ),
                            Some(LoadState::Failed(error)) => (
                                IconName::TriangleAlert,
                                "This page could not be loaded".to_string(),
                                error.clone(),
                                colors.warning,
                            ),
                            Some(LoadState::Crashed(error)) => (
                                IconName::TriangleAlert,
                                "This tab crashed".to_string(),
                                error.clone(),
                                colors.danger,
                            ),
                            _ => (
                                IconName::Compass,
                                "Zen Rust".to_string(),
                                engine_error.clone().unwrap_or_else(|| {
                                    "Search or enter an address to start browsing".to_string()
                                }),
                                colors.accent,
                            ),
                        };
                        div()
                            .size_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                div()
                                    .w(px(self.dialog_width(420.0)))
                                    .flex()
                                    .flex_col()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .size(px(56.0))
                                            .rounded_xl()
                                            .border_1()
                                            .border_color(colors.border)
                                            .bg(colors.overlay)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(Icon::new(icon).size(IconSize::Xl).color(tint)),
                                    )
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(heading),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(colors.fg_muted)
                                            .text_center()
                                            .child(detail),
                                    )
                                    .when(load.is_none(), |el| {
                                        el.child(
                                            div()
                                                .mt_2()
                                                .px_2()
                                                .py_1()
                                                .rounded_md()
                                                .border_1()
                                                .border_color(colors.border)
                                                .text_xs()
                                                .text_color(colors.fg_subtle)
                                                .child("Ctrl+L focuses the address bar"),
                                        )
                                    }),
                            )
                            .into_any_element()
                    }
                };
                div()
                    .absolute()
                    .left(px(pane.x))
                    .top(px(pane.y))
                    .w(px(pane.width))
                    .h(px(pane.height))
                    .overflow_hidden()
                    .rounded(px(design::CONTENT_RADIUS))
                    .border_1()
                    .border_color(if is_active {
                        colors.border_strong
                    } else {
                        colors.border
                    })
                    .bg(colors.surface)
                    .child(
                        div()
                            .absolute()
                            .top(px(pane_header_height))
                            .left(px(0.0))
                            .right(px(0.0))
                            .bottom(px(0.0))
                            .child(body),
                    )
                    .when(split_meta.is_some() && is_active, |el| {
                        el.child(self.render_pane_header(pane, tab.as_ref(), is_active, cx))
                    })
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
                            .occlude()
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
                        let element = element
                            .hover(|el| el.bg(colors.accent.opacity(0.12)))
                            .active(|el| el.bg(colors.accent.opacity(0.22)))
                            .child(if horizontal {
                                div()
                                    .absolute()
                                    .left(px(hit / 2.0))
                                    .top(px(0.0))
                                    .bottom(px(0.0))
                                    .w(px(1.0))
                                    .bg(colors.border_strong)
                            } else {
                                div()
                                    .absolute()
                                    .top(px(hit / 2.0))
                                    .left(px(0.0))
                                    .right(px(0.0))
                                    .h(px(1.0))
                                    .bg(colors.border_strong)
                            });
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
                            zen_state::GlanceTrigger::AltClick => {
                                event.modifiers.alt || this.keyboard_alt_pressed
                            }
                            zen_state::GlanceTrigger::CtrlClick => {
                                event.modifiers.control || this.keyboard_control_pressed
                            }
                            zen_state::GlanceTrigger::ShiftClick => {
                                event.modifiers.shift || this.keyboard_shift_pressed
                            }
                        };
                        let auto_glance_target = this
                            .state
                            .tab(target)
                            .is_some_and(|tab| tab.pinned || tab.essential);
                        if let Some(engine) = &this.engine {
                            if glance_click {
                                engine.shared().set_glance_pending(target);
                            } else if auto_glance_target {
                                engine.shared().set_auto_glance_pending(target);
                            } else {
                                engine.shared().clear_glance_pending(target);
                            }
                        }
                        if this.state.active_tab != Some(target) {
                            this.select_tab(target, cx);
                        }
                        this.queue_mouse_input_and_flush(
                            target,
                            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                servo::MouseButtonAction::Down,
                                servo::MouseButton::Primary,
                                point,
                            )),
                            window,
                            cx,
                        );
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    if let Some((target, point)) = this.web_target(event.position) {
                        this.queue_mouse_input_and_flush(
                            target,
                            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                servo::MouseButtonAction::Up,
                                servo::MouseButton::Primary,
                                point,
                            )),
                            window,
                            cx,
                        );
                    }
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    if let Some((target, point)) = this.web_target(event.position) {
                        if this.state.active_tab != Some(target) {
                            this.select_tab(target, cx);
                        }
                        this.queue_mouse_input_and_flush(
                            target,
                            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                servo::MouseButtonAction::Down,
                                servo::MouseButton::Secondary,
                                point,
                            )),
                            window,
                            cx,
                        );
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Right,
                cx.listener(|this, event: &MouseUpEvent, window, cx| {
                    if let Some((target, point)) = this.web_target(event.position) {
                        this.queue_mouse_input_and_flush(
                            target,
                            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                                servo::MouseButtonAction::Up,
                                servo::MouseButton::Secondary,
                                point,
                            )),
                            window,
                            cx,
                        );
                    }
                }),
            )
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, window, cx| {
                if let Some((target, point)) = this.web_target(event.position) {
                    this.queue_mouse_input_and_flush(
                        target,
                        servo::InputEvent::MouseMove(servo::MouseMoveEvent::new(point)),
                        window,
                        cx,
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
                    this.wake_engine();
                }
            }))
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, _| {
                if Self::modifier_key(&event.keystroke) {
                    this.track_modifier_key(&event.keystroke, true);
                } else if this.web_focus.is_focused(window) {
                    this.forward_key(&event.keystroke, true);
                }
            }))
            .on_key_up(cx.listener(|this, event: &KeyUpEvent, window, _| {
                if Self::modifier_key(&event.keystroke) {
                    this.track_modifier_key(&event.keystroke, false);
                } else if this.web_focus.is_focused(window) {
                    this.forward_key(&event.keystroke, false);
                }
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
                        this.mark_state_dirty();
                        cx.notify();
                    }
                }),
            )
            .when(self.integrated_toolbar_visible(), |el| {
                el.child(self.render_integrated_toolbar(window, cx))
            })
            .child(
                div()
                    .absolute()
                    .left(px(0.0))
                    .right(px(0.0))
                    .top(px(if self.integrated_toolbar_visible() {
                        design::SINGLE_TOOLBAR_HEIGHT + 8.0
                    } else {
                        0.0
                    }))
                    .bottom(px(0.0))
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
                    }),
            )
    }

    fn render_find_bar(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let viewport_width = f32::from(window.viewport_size().width);
        let width = find_bar_width(viewport_width);
        let top = 8.0
            + if self.content_unsandboxed {
                self.warning_strip_height()
            } else {
                0.0
            };
        div()
            .absolute()
            .top(px(top))
            .right(px(20.0))
            .h(px(40.0))
            .w(px(width))
            .flex()
            .items_center()
            .gap_2()
            .px_2()
            .bg(theme.colors.overlay)
            .rounded_lg()
            .border_1()
            .border_color(theme.colors.border)
            .shadow_lg()
            .occlude()
            .child(
                div().flex_1().child(
                    Input::new(&self.find_input)
                        .size(ControlSize::Md)
                        .clearable(),
                ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.colors.fg_muted)
                    .whitespace_nowrap()
                    .child(if self.find_failed {
                        "Unavailable".to_string()
                    } else if self.find_query_text.trim().is_empty() {
                        "Find".to_string()
                    } else if let Some(count) = self.find_matches {
                        format!("{count}")
                    } else {
                        "…".to_string()
                    }),
            )
            .child(
                Self::button(
                    "find-prev",
                    IconName::ChevronUp,
                    "Previous match",
                    self.find_matches.unwrap_or(0) == 0,
                    cx.listener(|this, _, _, cx| {
                        this.find_step(true);
                        cx.notify();
                    }),
                )
                .size(ControlSize::Md),
            )
            .child(
                Self::button(
                    "find-next",
                    IconName::ChevronDown,
                    "Next match",
                    self.find_matches.unwrap_or(0) == 0,
                    cx.listener(|this, _, _, cx| {
                        this.find_step(false);
                        cx.notify();
                    }),
                )
                .size(ControlSize::Md),
            )
            .child(
                Self::button(
                    "close-find",
                    IconName::X,
                    "Close find",
                    false,
                    cx.listener(|this, _, window, cx| {
                        this.find_visible = false;
                        this.invalidate_find();
                        window.focus(&this.web_focus.clone(), cx);
                        cx.notify();
                    }),
                )
                .size(ControlSize::Md),
            )
    }

    fn render_split_picker(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        if !self.split_picker_open {
            return div().into_any_element();
        }
        let rows: Vec<_> = self
            .empty_split_candidates()
            .into_iter()
            .filter_map(|id| self.state.tab(id).cloned().map(|tab| (id, tab)))
            .collect();
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.36))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.split_picker_open = false;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(self.dialog_width(430.0)))
                    .max_h(px(470.0))
                    .id("split-picker-scroll")
                    .overflow_y_scroll()
                    .rounded_xl()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .child("Replace empty split pane"),
                            )
                            .child(Self::button(
                                "close-split-picker",
                                IconName::X,
                                "Cancel without changing the split",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.split_picker_open = false;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child("Choose an existing unsplit tab in the same workspace and privacy context. Cancel leaves the untouched blank pane unchanged; confirming removes only that blank pane and preserves layout, ratios and history."),
                    )
                    .children(rows.into_iter().map(|(id, tab)| {
                        let title = tab.display_title().to_string();
                        let subtitle = display_url_host(&tab.url);
                        div()
                            .id(("split-picker-row", uuid_key(&id.0)))
                            .p_2()
                            .rounded_lg()
                            .hover(|el| el.bg(colors.hover))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.replace_empty_split_pane(id, cx);
                                }),
                            )
                            .child(div().text_sm().child(title))
                            .child(div().text_xs().text_color(colors.fg_muted).child(subtitle))
                            .into_any_element()
                    })),
            )
            .into_any_element()
    }

    fn render_bookmark_edit(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        if self.bookmark_editing.is_none() {
            return div().into_any_element();
        }
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("bookmark-edit-dialog")
                    .role(gpui::Role::Dialog)
                    .aria_label("Edit bookmark")
                    .w(px(self.dialog_width(430.0)))
                    .max_h(px(self.dialog_max_height()))
                    .overflow_y_scroll()
                    .rounded_xl()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Edit bookmark"))
                    .child(div().text_xs().text_color(colors.fg_muted).child("Title"))
                    .child(Input::new(&self.bookmark_title_input))
                    .child(div().text_xs().text_color(colors.fg_muted).child("URL"))
                    .child(Input::new(&self.bookmark_url_input))
                    .child(div().text_xs().text_color(colors.fg_muted).child("Folder"))
                    .child(Input::new(&self.bookmark_folder_input))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child("The bookmark keeps its stable id. Duplicate canonical URLs are rejected without changing the existing bookmark."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("bookmark-edit-cancel", "Cancel")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.bookmark_editing = None;
                                        window.focus(&this.web_focus.clone(), cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new("bookmark-edit-save", "Save")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.confirm_bookmark_edit(cx);
                                        if this.bookmark_editing.is_none() {
                                            window.focus(&this.web_focus.clone(), cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_history_delete_confirmation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let Some(request) = self.history_delete_confirmation.clone() else {
            return div().into_any_element();
        };
        let (title, detail) = match request {
            HistoryDeleteRequest::Url(url) => (
                "Delete history for this URL?".to_string(),
                format!("All local history entries for {url} will be removed. This cannot be undone."),
            ),
            HistoryDeleteRequest::Range { label, .. } => (
                format!("Delete history for {label}?"),
                "All local history entries in this date scope will be removed. This cannot be undone.".to_string(),
            ),
        };
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(self.dialog_width(430.0)))
                    .rounded_xl()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(title))
                    .child(div().text_sm().text_color(colors.fg_muted).child(detail))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("history-delete-cancel", "Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.history_delete_confirmation = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new("history-delete-confirm", "Delete")
                                    .variant(ButtonVariant::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_history_delete(cx)
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_panel(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let colors = theme.colors.clone();
        let query = self.library_query.trim().to_lowercase();
        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width);
        let viewport_h = f32::from(viewport.height);
        let panel_w = (viewport_w - 32.0).clamp(180.0, 620.0);
        let panel_h = (viewport_h - self.warning_strip_height() - 34.0).clamp(140.0, 680.0);
        let top = self.warning_strip_height() + 10.0;
        let mode = if self.show_history {
            "history"
        } else if self.show_downloads {
            "downloads"
        } else {
            "bookmarks"
        };
        let mut content: Vec<gpui::AnyElement> = Vec::new();

        if mode == "bookmarks" {
            let mut grouped: BTreeMap<String, Vec<zen_state::Bookmark>> = BTreeMap::new();
            for bookmark in &self.state.bookmarks {
                if library_text_matches(&query, &[&bookmark.title, &bookmark.url, &bookmark.folder])
                {
                    grouped
                        .entry(bookmark.folder.clone())
                        .or_default()
                        .push(bookmark.clone());
                }
            }
            if grouped.is_empty() {
                content.push(
                    div()
                        .text_sm()
                        .text_color(colors.fg_muted)
                        .child(if self.state.bookmarks.is_empty() {
                            "No bookmarks yet. Use Ctrl+D or the bookmark button."
                        } else {
                            "No bookmarks match this filter."
                        })
                        .into_any_element(),
                );
            }
            for (folder, bookmarks) in grouped {
                content.push(
                    div()
                        .pt_2()
                        .text_xs()
                        .font_weight(gpui::FontWeight::SEMIBOLD)
                        .text_color(colors.fg_muted)
                        .child(format!("{} · {}", folder.to_uppercase(), bookmarks.len()))
                        .into_any_element(),
                );
                for bookmark in bookmarks {
                    let id = bookmark.id.clone();
                    let url = bookmark.url.clone();
                    let key = string_key(&bookmark.id);
                    content.push(
                        div()
                            .id(("library-bookmark-row", key))
                            .role(gpui::Role::Button)
                            .aria_label(format!("{} — {}", bookmark.title, url))
                            .tab_index(0)
                            .focus_visible(|el| el.bg(colors.hover.opacity(0.72)))
                            .p_2()
                            .rounded_lg()
                            .hover(|el| el.bg(colors.hover.opacity(0.72)))
                            .on_click(cx.listener({
                                let url = url.clone();
                                move |this, _, _, cx| {
                                    this.navigate_active(&url, cx);
                                    this.show_history = false;
                                    this.show_downloads = false;
                                    this.show_bookmarks = false;
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .child(bookmark.title.clone()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.fg_muted)
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .child(url.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                Self::button(
                                                    ("bookmark-open-new", key),
                                                    IconName::ExternalLink,
                                                    "Open in a new tab",
                                                    false,
                                                    cx.listener({
                                                        let url = url.clone();
                                                        move |this, _, _, cx| {
                                                            this.new_tab(&url, false, cx);
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            )
                                            .child(
                                                Self::button(
                                                    ("bookmark-copy", key),
                                                    IconName::Copy,
                                                    "Copy URL",
                                                    false,
                                                    cx.listener({
                                                        let url = url.clone();
                                                        move |this, _, _, cx| {
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(
                                                                    url.clone(),
                                                                ),
                                                            );
                                                            this.status =
                                                                "Copied bookmark URL".into();
                                                            cx.notify();
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            )
                                            .child(
                                                Self::button(
                                                    ("bookmark-edit", key),
                                                    IconName::Pencil,
                                                    "Edit title, URL and folder",
                                                    false,
                                                    cx.listener({
                                                        let id = id.clone();
                                                        move |this, _, _, cx| {
                                                            this.open_bookmark_edit(&id, cx);
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            )
                                            .child(
                                                Self::button(
                                                    ("bookmark-delete", key),
                                                    IconName::Trash2,
                                                    "Delete bookmark",
                                                    false,
                                                    cx.listener({
                                                        let id = id.clone();
                                                        move |this, _, _, cx| {
                                                            if this
                                                                .state
                                                                .delete_bookmark(&id)
                                                                .is_some()
                                                            {
                                                                this.status =
                                                                    "Bookmark deleted".into();
                                                                this.mark_state_dirty();
                                                            }
                                                            cx.notify();
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            }
        } else if mode == "history" {
            let entries: Vec<_> = self
                .state
                .history
                .iter()
                .filter(|entry| library_text_matches(&query, &[&entry.title, &entry.url]))
                .cloned()
                .collect();
            let mut grouped: BTreeMap<i64, (String, Vec<zen_state::HistoryEntry>)> =
                BTreeMap::new();
            for entry in entries {
                let (day, label) = history_day(entry.timestamp_unix);
                grouped
                    .entry(day)
                    .or_insert_with(|| (label, Vec::new()))
                    .1
                    .push(entry);
            }
            if grouped.is_empty() {
                content.push(
                    div()
                        .text_sm()
                        .text_color(colors.fg_muted)
                        .child(if self.private {
                            "Private windows never persist browsing history."
                        } else if self.state.history.is_empty() {
                            "No local history yet."
                        } else {
                            "No history entries match this filter."
                        })
                        .into_any_element(),
                );
            }
            for (day, (label, mut entries)) in grouped.into_iter().rev() {
                entries.sort_by_key(|entry| entry.timestamp_unix);
                entries.reverse();
                let count = entries.len();
                let start_unix = day * 86_400;
                let end_unix = start_unix + 86_399;
                content.push(
                    div()
                        .pt_2()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(colors.fg_muted)
                                .child(format!("{label} · {count}")),
                        )
                        .child(
                            Self::button(
                                ("history-clear-day", day as u64),
                                IconName::Trash2,
                                "Delete this date's history after confirmation",
                                false,
                                cx.listener({
                                    let label = label.clone();
                                    move |this, _, _, cx| {
                                        this.history_delete_confirmation =
                                            Some(HistoryDeleteRequest::Range {
                                                start_unix,
                                                end_unix,
                                                label: label.clone(),
                                            });
                                        cx.notify();
                                    }
                                }),
                            )
                            .size(ControlSize::Sm),
                        )
                        .into_any_element(),
                );
                for entry in entries {
                    let url = entry.url.clone();
                    let key = string_key(&url);
                    content.push(
                        div()
                            .id(("library-history-row", key))
                            .role(gpui::Role::Button)
                            .aria_label(format!(
                                "{} — {}",
                                if entry.title.trim().is_empty() {
                                    url.as_str()
                                } else {
                                    entry.title.as_str()
                                },
                                url
                            ))
                            .tab_index(0)
                            .focus_visible(|el| el.bg(colors.hover.opacity(0.72)))
                            .p_2()
                            .rounded_lg()
                            .hover(|el| el.bg(colors.hover.opacity(0.72)))
                            .on_click(cx.listener({
                                let url = url.clone();
                                move |this, _, _, cx| {
                                    this.navigate_active(&url, cx);
                                    this.show_history = false;
                                    this.show_downloads = false;
                                    this.show_bookmarks = false;
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .child(
                                                div()
                                                    .text_sm()
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .child(if entry.title.trim().is_empty() {
                                                        url.clone()
                                                    } else {
                                                        entry.title.clone()
                                                    }),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(colors.fg_muted)
                                                    .whitespace_nowrap()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .child(url.clone()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                cx.stop_propagation();
                                            })
                                            .child(
                                                Self::button(
                                                    ("history-open-new", key),
                                                    IconName::ExternalLink,
                                                    "Open in a new tab",
                                                    false,
                                                    cx.listener({
                                                        let url = url.clone();
                                                        move |this, _, _, cx| {
                                                            this.new_tab(&url, false, cx);
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            )
                                            .child(
                                                Self::button(
                                                    ("history-copy", key),
                                                    IconName::Copy,
                                                    "Copy URL",
                                                    false,
                                                    cx.listener({
                                                        let url = url.clone();
                                                        move |this, _, _, cx| {
                                                            cx.write_to_clipboard(
                                                                gpui::ClipboardItem::new_string(
                                                                    url.clone(),
                                                                ),
                                                            );
                                                            this.status =
                                                                "Copied history URL".into();
                                                            cx.notify();
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            )
                                            .child(
                                                Self::button(
                                                    ("history-delete", key),
                                                    IconName::Trash2,
                                                    "Delete this URL's history after confirmation",
                                                    false,
                                                    cx.listener({
                                                        let url = url.clone();
                                                        move |this, _, _, cx| {
                                                            this.history_delete_confirmation =
                                                                Some(HistoryDeleteRequest::Url(
                                                                    url.clone(),
                                                                ));
                                                            cx.notify();
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            ),
                                    ),
                            )
                            .into_any_element(),
                    );
                }
            }
        } else {
            let downloads: Vec<_> = self
                .state
                .downloads
                .iter()
                .rev()
                .filter(|download| {
                    library_text_matches(
                        &query,
                        &[&download.file_name, &download.url, &download.path],
                    )
                })
                .cloned()
                .collect();
            if downloads.is_empty() {
                content.push(
                    div()
                        .text_sm()
                        .text_color(colors.fg_muted)
                        .child("No downloads. Explicitly consented text-document saves appear here; binary downloads and HTML download-attribute attribution are unsupported by Servo 0.9.")
                        .into_any_element(),
                );
            }
            for download in downloads {
                let key = string_key(&download.id);
                let name = if download.file_name.trim().is_empty() {
                    PathBuf::from(&download.path)
                        .file_name()
                        .map(|name| name.to_string_lossy().to_string())
                        .filter(|name| !name.is_empty())
                        .unwrap_or_else(|| "download.txt".into())
                } else {
                    download.file_name.clone()
                };
                let total = download
                    .total
                    .map(|total| format!(" / {total}"))
                    .unwrap_or_default();
                let path = if download.path.trim().is_empty() {
                    "not written".to_string()
                } else {
                    download.path.clone()
                };
                content.push(
                    div()
                        .id(("library-download-row", key))
                        .p_2()
                        .rounded_lg()
                        .border_1()
                        .border_color(colors.border.opacity(0.45))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .child(div().text_sm().child(name))
                                        .child(div().text_xs().text_color(colors.fg_muted).child(
                                            format!(
                                                "{:?} · {} bytes{} · {}",
                                                download.state,
                                                download.received,
                                                total,
                                                download.content_type
                                            ),
                                        ))
                                        .child(
                                            div()
                                                .text_xs()
                                                .text_color(colors.fg_subtle)
                                                .whitespace_nowrap()
                                                .overflow_hidden()
                                                .text_ellipsis()
                                                .child(format!("{path} ← {}", download.url)),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1()
                                        .when(matches!(download.state, DownloadState::Failed(_)), |el| {
                                            el.child(
                                                Self::button(
                                                    ("download-retry", key),
                                                    IconName::RotateCw,
                                                    "Retry with the source page open and explicit consent",
                                                    false,
                                                    cx.listener({
                                                        let id = download.id.clone();
                                                        move |this, _, _, cx| {
                                                            this.retry_failed_download(&id, cx);
                                                        }
                                                    }),
                                                )
                                                .size(ControlSize::Sm),
                                            )
                                        })
                                        .child(
                                            Self::button(
                                                ("download-copy-source", key),
                                                IconName::Copy,
                                                "Copy source URL",
                                                false,
                                                cx.listener({
                                                    let url = download.url.clone();
                                                    move |this, _, _, cx| {
                                                        cx.write_to_clipboard(
                                                            gpui::ClipboardItem::new_string(
                                                                url.clone(),
                                                            ),
                                                        );
                                                        this.status =
                                                            "Copied download source URL".into();
                                                        cx.notify();
                                                    }
                                                }),
                                            )
                                            .size(ControlSize::Sm),
                                        ),
                                ),
                        )
                        .into_any_element(),
                );
            }
        }

        let mut tab_buttons = Vec::new();
        for (id, label, active) in [
            ("library-tab-bookmarks", "Bookmarks", mode == "bookmarks"),
            ("library-tab-history", "History", mode == "history"),
            ("library-tab-downloads", "Downloads", mode == "downloads"),
        ] {
            tab_buttons.push(
                ely_core::buttons::Button::new(id, label)
                    .variant(if active {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Ghost
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.show_bookmarks = id == "library-tab-bookmarks";
                        this.show_history = id == "library-tab-history";
                        this.show_downloads = id == "library-tab-downloads";
                        cx.notify();
                    }))
                    .into_any_element(),
            );
        }

        div()
            .absolute()
            .right(px(12.0))
            .top(px(top))
            .w(px(panel_w))
            .h(px(panel_h))
            .id("library-panel-scroll")
            .overflow_scroll()
            .rounded_xl()
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .shadow_lg()
            .p_3()
            .flex()
            .flex_col()
            .gap_2()
            .occlude()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child("Library"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .when(mode == "downloads" && self.active_download.is_some(), |el| {
                                el.child(
                                    Self::button(
                                        "cancel-active-download",
                                        IconName::X,
                                        "Cancel the active text download before anything is written",
                                        false,
                                        cx.listener(|this, _, _, cx| {
                                            this.cancel_active_download();
                                            cx.notify();
                                        }),
                                    )
                                    .size(ControlSize::Sm),
                                )
                            })
                            .when(mode == "downloads", |el| {
                                el.child(
                                    Self::button(
                                        "open-download-folder",
                                        IconName::Folder,
                                        "Open bounded profile downloads folder (never executes files)",
                                        false,
                                        cx.listener(|this, _, _, cx| {
                                            this.open_downloads_folder();
                                            cx.notify();
                                        }),
                                    )
                                    .size(ControlSize::Sm),
                                )
                            })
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
                    ),
            )
            .child(div().flex().gap_1().children(tab_buttons))
            .child(Input::new(&self.library_input))
            .when(mode == "downloads", |el| {
                el.child(
                    div()
                        .text_xs()
                        .text_color(colors.warning)
                        .child("Rows are metadata, not navigation masquerades. Saved files are never executed; unsupported binary downloads remain unavailable."),
                )
            })
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .id("library-results-scroll")
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .children(content),
            )
    }

    fn has_open_overlay(&self) -> bool {
        self.show_palette
            || self.show_menu
            || self.tab_menu.is_some()
            || self.workspace_menu.is_some()
            || self.workspace_editing.is_some()
            || self.workspace_create_open
            || self.workspace_delete_confirmation.is_some()
            || self.download_confirmation.is_some()
            || self.show_history
            || self.show_downloads
            || self.show_bookmarks
            || self.show_settings
            || self.find_visible
            || self.pane_layout_menu.is_some()
            || self.split_picker_open
            || self.bookmark_editing.is_some()
            || self.history_delete_confirmation.is_some()
            || self.clear_confirmation.is_some()
            || self.import_confirmation.is_some()
            || self.reader_document.is_some()
            || self.unload_dialog.is_some()
            || self.permission_request.is_some()
            || self._glance.is_some()
    }

    /// Escape is captured by the address input subtree before the root key
    /// binding when the omnibox still holds focus after navigation. Route it by
    /// priority instead of always just blurring the address field.
    fn handle_escape_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let loading = self
            .state
            .active_tab()
            .is_some_and(|tab| matches!(tab.load, Some(LoadState::Loading)));
        if self.has_open_overlay() || self.web_fullscreen || loading {
            self.close_overlays(window, cx);
        } else {
            self.cancel_address_input(window, cx);
        }
    }

    fn close_overlays(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let had_overlay = self.has_open_overlay();
        self.show_palette = false;
        self.show_menu = false;
        self.tab_menu = None;
        self.workspace_menu = None;
        self.workspace_editing = None;
        self.workspace_create_open = false;
        self.workspace_delete_confirmation = None;
        if self.download_confirmation.is_some() {
            self.download_confirmation = None;
            self.status = "Download cancelled; nothing was written".into();
        }
        self.show_history = false;
        self.show_downloads = false;
        self.show_bookmarks = false;
        self.show_settings = false;
        if self.find_visible {
            self.invalidate_find();
        }
        self.find_visible = false;
        self.pane_layout_menu = None;
        self.split_picker_open = false;
        self.bookmark_editing = None;
        self.history_delete_confirmation = None;
        self.clear_confirmation = None;
        self.import_confirmation = None;
        self.reader_document = None;
        if let Some((_, request)) = self.unload_dialog.take() {
            // Escape means stay: never discard unsaved page state without an
            // explicit Leave click.
            request.deny();
        }
        if let Some((_, feature, origin, request)) = self.permission_request.take() {
            request.deny();
            self.status = format!("Permission denied for {origin}: {feature}");
        }
        self.split_selection.clear();
        self.embedder_controls.clear();
        if self._glance.is_some() {
            self.close_glance();
        }
        if !had_overlay
            && self.web_fullscreen
            && let (Some(active), Some(engine)) = (self.state.active_tab, &self.engine)
        {
            engine.exit_fullscreen(active);
        }
        if !had_overlay
            && self
                .state
                .active_tab()
                .is_some_and(|tab| matches!(tab.load, Some(LoadState::Loading)))
        {
            self.active_engine_call(|engine, id| {
                engine.stop(id);
            });
            self.status = "Stopped loading".into();
        }
        if had_overlay {
            window.focus(&self.web_focus.clone(), cx);
        }
        cx.notify();
    }

    fn menu_row(
        &mut self,
        id: &'static str,
        icon: IconName,
        label: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
        action: impl Fn(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        div()
            .id(id)
            .role(gpui::Role::MenuItem)
            .aria_label(label)
            .h(px(34.0))
            .px_2()
            .rounded_md()
            .flex()
            .items_center()
            .gap_2()
            .text_sm()
            .text_color(if disabled {
                colors.fg_disabled
            } else {
                colors.fg
            })
            .when(!disabled, |el| {
                el.tab_index(0)
                    .focus_visible(|el| el.bg(colors.hover))
                    .hover(|el| el.bg(colors.hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        action(this, window, cx);
                        this.show_menu = false;
                        this.tab_menu = None;
                        this.workspace_menu = None;
                        cx.notify();
                    }))
            })
            .child(Icon::new(icon).size(IconSize::Md).color(if disabled {
                colors.fg_disabled
            } else {
                colors.fg_muted
            }))
            .child(label)
    }

    fn render_tab_menu(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let Some(menu) = self.tab_menu else {
            return div().into_any_element();
        };
        let tab_id = menu.tab;
        let tab = self.state.tab(tab_id).cloned();
        let url = tab.as_ref().map(|tab| tab.url.clone()).unwrap_or_default();
        let duplicate_url = url.clone();
        let close_duplicate_url = url.clone();
        let private = tab.as_ref().is_some_and(|tab| tab.private);
        let pinned = tab.as_ref().is_some_and(|tab| tab.pinned);
        let muted = tab.as_ref().is_some_and(|tab| tab.muted);
        let active = self.state.active_tab == Some(tab_id);
        let can_sleep = !active
            && !pinned
            && tab
                .as_ref()
                .is_some_and(|tab| !tab.essential && tab.lifecycle != TabLifecycle::Suspended);
        let duplicate_count = self
            .state
            .tabs
            .iter()
            .filter(|item| item.id != tab_id && item.url == url)
            .count();
        let viewport = window.viewport_size();
        let width = 250.0_f32.min((f32::from(viewport.width) - 8.0).max(120.0));
        let max_height = (f32::from(viewport.height) - 8.0).clamp(120.0, 620.0);
        let left = (menu.x - 8.0).clamp(4.0, (f32::from(viewport.width) - width - 8.0).max(4.0));
        let top = (menu.y - 4.0).clamp(
            4.0,
            (f32::from(viewport.height) - max_height - 4.0).max(4.0),
        );
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .max_h(px(max_height))
            .id("tab-context-menu-scroll")
            .overflow_y_scroll()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.overlay)
            .shadow_lg()
            .p_1()
            .flex()
            .flex_col()
            .occlude()
            .child(
                self.menu_row(
                    "tab-menu-new-below",
                    IconName::Plus,
                    "New Tab Below",
                    false,
                    cx,
                    move |this, window, cx| {
                        let new_id = this.new_tab_and_focus_address(window, cx);
                        if let Some(index) = this.state.tabs.iter().position(|tab| tab.id == tab_id)
                        {
                            this.state.move_tab(new_id, index + 1);
                            this.mark_state_dirty();
                        }
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-split",
                    IconName::Columns2,
                    "Add Split View…",
                    false,
                    cx,
                    move |this, _, cx| {
                        this.select_tab(tab_id, cx);
                        this.split_active_with_recent(SplitLayout::Horizontal, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-new-empty-split",
                    IconName::Columns2,
                    "New Empty Split",
                    false,
                    cx,
                    move |this, _, cx| {
                        this.select_tab(tab_id, cx);
                        this.new_empty_split(cx);
                    },
                )
                .into_any_element(),
            )
            .child(div().h(px(1.0)).mx_2().my_1().bg(colors.border))
            .child(
                self.menu_row(
                    "tab-menu-reload",
                    IconName::RotateCw,
                    "Reload Tab",
                    false,
                    cx,
                    move |this, _, cx| {
                        if let Some(engine) = &this.engine {
                            engine.reload(tab_id);
                            this.wake_engine();
                        }
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-mute",
                    IconName::VolumeX,
                    if muted {
                        "Unmute Tab Media"
                    } else {
                        "Mute Tab Media"
                    },
                    false,
                    cx,
                    move |this, _, cx| {
                        this.set_tab_muted(tab_id, !muted, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-label",
                    IconName::Pencil,
                    "Change Label…",
                    false,
                    cx,
                    move |this, window, cx| {
                        this.open_tab_rename(tab_id, window, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-pin",
                    if pinned {
                        IconName::PinOff
                    } else {
                        IconName::Pin
                    },
                    if pinned { "Unpin Tab" } else { "Pin Tab" },
                    false,
                    cx,
                    move |this, _, cx| {
                        this.state.toggle_pinned(tab_id);
                        this.mark_state_dirty();
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-unload",
                    IconName::Moon,
                    "Unload Tab",
                    !can_sleep,
                    cx,
                    move |this, _, cx| {
                        this.manual_sleep_tab(tab_id);
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-duplicate",
                    IconName::Copy,
                    "Duplicate Tab",
                    false,
                    cx,
                    move |this, _, cx| {
                        this.new_tab(&duplicate_url, private, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-bookmark",
                    IconName::Star,
                    "Bookmark Tab…",
                    false,
                    cx,
                    move |this, _, cx| {
                        this.open_bookmark_editor_for_tab(tab_id, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-select-all",
                    IconName::Check,
                    "Select All Tabs",
                    false,
                    cx,
                    move |this, _, cx| {
                        this.split_selection = this
                            .state
                            .ordered_workspace_tabs(this.state.active_workspace)
                            .into_iter()
                            .take(4)
                            .map(|tab| tab.id)
                            .collect();
                        this.status = "Selected up to four tabs for split view".into();
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(div().h(px(1.0)).mx_2().my_1().bg(colors.border))
            .child(
                self.menu_row(
                    "tab-menu-close-duplicates",
                    IconName::Copy,
                    "Close Duplicate Tabs",
                    duplicate_count == 0,
                    cx,
                    move |this, _, cx| {
                        let duplicates: Vec<_> = this
                            .state
                            .tabs
                            .iter()
                            .filter(|item| item.id != tab_id && item.url == close_duplicate_url)
                            .map(|item| item.id)
                            .collect();
                        for duplicate in duplicates {
                            this.close_tab(duplicate, cx);
                        }
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-close",
                    IconName::X,
                    "Close Tab",
                    false,
                    cx,
                    move |this, _, cx| {
                        this.close_tab(tab_id, cx);
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "tab-menu-reopen",
                    IconName::Undo2,
                    "Reopen Closed Tab",
                    self.state.closed.is_empty(),
                    cx,
                    move |this, _, cx| {
                        this.reopen_tab(cx);
                    },
                )
                .into_any_element(),
            )
            .into_any_element()
    }

    fn render_workspace_menu(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let Some(menu) = self.workspace_menu else {
            return div().into_any_element();
        };
        let workspace = menu.workspace;
        let only_workspace = self.state.workspaces.len() <= 1;
        let width = 230.0;
        let height = 112.0;
        let viewport = window.viewport_size();
        let left = (menu.x - 8.0).clamp(4.0, (f32::from(viewport.width) - width - 8.0).max(4.0));
        let top = (menu.y - 4.0).clamp(4.0, (f32::from(viewport.height) - height - 8.0).max(4.0));
        div()
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.overlay)
            .shadow_lg()
            .p_1()
            .flex()
            .flex_col()
            .occlude()
            .child(
                self.menu_row(
                    "workspace-menu-rename",
                    IconName::Pencil,
                    "Rename Workspace…",
                    false,
                    cx,
                    move |this, window, cx| {
                        this.open_workspace_rename(workspace, window, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "workspace-menu-edit-appearance",
                    IconName::Settings,
                    "Edit Workspace Appearance…",
                    false,
                    cx,
                    move |this, window, cx| {
                        const COLORS: [&str; 5] =
                            ["#8b8b93", "#7990aa", "#7f9f88", "#a58a79", "#987f9f"];
                        const ICONS: [&str; 6] =
                            ["folder", "layers", "rocket", "book", "code", "home"];
                        if let Some(existing) = this
                            .state
                            .workspaces
                            .iter()
                            .find(|item| item.id == workspace)
                            .cloned()
                        {
                            this.workspace_create_color_index = COLORS
                                .iter()
                                .position(|color| *color == existing.color)
                                .unwrap_or(0);
                            this.workspace_create_icon_index = ICONS
                                .iter()
                                .position(|icon| *icon == existing.icon)
                                .unwrap_or(0);
                            this.workspace_create_editing = Some(workspace);
                            this.workspace_create_open = true;
                            this.workspace_menu = None;
                            this.workspace_name_input.update(cx, |input, cx| {
                                input.set_text(existing.name, cx);
                            });
                            let input_focus = this.workspace_name_input.read(cx).focus().clone();
                            window.focus(&input_focus, cx);
                        }
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "workspace-menu-delete",
                    IconName::Trash2,
                    "Delete Workspace…",
                    only_workspace,
                    cx,
                    move |this, _, cx| {
                        this.workspace_delete_confirmation = Some(workspace);
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .into_any_element()
    }

    fn render_tab_rename(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        if self.tab_renaming.is_none() {
            return div().into_any_element();
        }
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(self.dialog_width(360.0)))
                    .max_h(px(self.dialog_max_height()))
                    .id("tab-rename-dialog")
                    .overflow_y_scroll()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.overlay)
                    .shadow_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Change tab label"),
                    )
                    .child(Input::new(&self.tab_name_input))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child("Leave empty to use the page title."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("tab-rename-cancel", "Cancel")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.tab_renaming = None;
                                        window.focus(&this.web_focus.clone(), cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new("tab-rename-save", "Save")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let name = this.tab_name_input.read(cx).text().to_string();
                                        this.confirm_tab_rename(&name, cx);
                                        window.focus(&this.web_focus.clone(), cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_workspace_rename(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        if self.workspace_editing.is_none() {
            return div().into_any_element();
        }
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(self.dialog_width(360.0)))
                    .max_h(px(self.dialog_max_height()))
                    .id("workspace-rename-dialog")
                    .overflow_y_scroll()
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.overlay)
                    .shadow_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Rename workspace"),
                    )
                    .child(Input::new(&self.workspace_name_input))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("workspace-rename-cancel", "Cancel")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workspace_editing = None;
                                        window.focus(&this.web_focus.clone(), cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new("workspace-rename-save", "Save")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        let name =
                                            this.workspace_name_input.read(cx).text().to_string();
                                        this.confirm_workspace_rename(&name, cx);
                                        window.focus(&this.web_focus.clone(), cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_workspace_create(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        if !self.workspace_create_open {
            return div().into_any_element();
        }
        let color_index = self
            .workspace_create_color_index
            .min(WORKSPACE_CREATE_COLORS.len() - 1);
        let icon_index = self
            .workspace_create_icon_index
            .min(WORKSPACE_CREATE_ICONS.len() - 1);
        let selected_color = WORKSPACE_CREATE_COLORS[color_index];
        let selected_icon = WORKSPACE_CREATE_ICONS[icon_index];
        let preview_color = Self::color_from_hex(selected_color, colors.accent);
        let preview_icon = Self::workspace_icon_named(selected_icon);
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(self.dialog_width(390.0)))
                    .max_h(px(self.dialog_max_height()))
                    .id("workspace-create-dialog")
                    .overflow_y_scroll()
                    .rounded_xl()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(if self.workspace_create_editing.is_some() {
                                "Edit workspace"
                            } else {
                                "Create workspace"
                            }),
                    )
                    .child(
                        div()
                            .h(px(38.0))
                            .px_2()
                            .rounded_lg()
                            .border_1()
                            .border_color(colors.border)
                            .bg(colors.sunken.opacity(0.65))
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(Icon::new(preview_icon).size(IconSize::Md).color(preview_color))
                            .child(
                                div()
                                    .text_sm()
                                    .text_color(colors.fg_muted)
                                    .child({
                                        let name = self
                                            .workspace_name_input
                                            .read(cx)
                                            .text()
                                            .trim()
                                            .to_string();
                                        if name.is_empty() {
                                            "Workspace preview".to_string()
                                        } else {
                                            name
                                        }
                                    }),
                            ),
                    )
                    .child(Input::new(&self.workspace_name_input))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child("Color"),
                    )
                    .child(
                        div().flex().gap_2().children(WORKSPACE_CREATE_COLORS.iter().enumerate().map(
                            |(index, value)| {
                                let selected = index == color_index;
                                let swatch = Self::color_from_hex(value, colors.accent);
                                div()
                                    .id(("workspace-create-color", index))
                                    .size(px(26.0))
                                    .rounded_full()
                                    .border_1()
                                    .border_color(if selected {
                                        colors.fg
                                    } else {
                                        colors.border
                                    })
                                    .bg(swatch)
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, _, cx| {
                                            this.workspace_create_color_index = index;
                                            cx.notify();
                                        }),
                                    )
                                    .into_any_element()
                            },
                        )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child("Icon"),
                    )
                    .child(
                        div().flex().gap_1().children(WORKSPACE_CREATE_ICONS.iter().enumerate().map(
                            |(index, value)| {
                                let selected = index == icon_index;
                                Self::button(
                                    ("workspace-create-icon", index),
                                    Self::workspace_icon_named(value),
                                    if selected { "Selected icon" } else { "Choose icon" },
                                    false,
                                    cx.listener(move |this, _, _, cx| {
                                        this.workspace_create_icon_index = index;
                                        cx.notify();
                                    }),
                                )
                                .size(ControlSize::Md)
                                .into_any_element()
                            },
                        )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child("Cancel always leaves the workspace list unchanged. The name is required; icon and color preview the persisted workspace identity. Workspace identity is organizational only and does not isolate cookies or storage."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("workspace-create-cancel", "Cancel")
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.workspace_create_open = false;
                                        this.workspace_create_editing = None;
                                        window.focus(&this.web_focus.clone(), cx);
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new(
                                    "workspace-create-save",
                                    if self.workspace_create_editing.is_some() {
                                        "Save"
                                    } else {
                                        "Create"
                                    },
                                )
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.submit_workspace_create(cx) {
                                            window.focus(&this.web_focus.clone(), cx);
                                        }
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_workspace_delete_confirmation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let Some(workspace) = self.workspace_delete_confirmation else {
            return div().into_any_element();
        };
        let name = self
            .state
            .workspaces
            .iter()
            .find(|item| item.id == workspace)
            .map(|item| item.name.clone())
            .unwrap_or_else(|| "workspace".into());
        let tab_count = self.state.workspace_tabs(workspace).count();
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(self.dialog_width(420.0)))
                    .rounded_lg()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.overlay)
                    .shadow_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Delete workspace?"),
                    )
                    .child(div().text_sm().text_color(colors.fg_muted).child(format!(
                        "Delete “{name}” and close its {tab_count} tab(s)? This cannot be undone."
                    )))
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("workspace-delete-cancel", "Cancel")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.workspace_delete_confirmation = None;
                                        cx.notify();
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new(
                                    "workspace-delete-confirm",
                                    "Delete workspace",
                                )
                                .variant(ButtonVariant::Danger)
                                .on_click(
                                    cx.listener(|this, _, _, cx| this.confirm_workspace_delete(cx)),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_download_confirmation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let Some(request) = self.download_confirmation.clone() else {
            return div().into_any_element();
        };
        let confirmed = Rc::new(Cell::new(false));
        let close_entity = cx.entity().downgrade();
        let close_confirmed = confirmed.clone();
        let mut dialog = Dialog::new("download-confirmation", "Save text document?", move |_, app| {
            if close_confirmed.get() {
                return;
            }
            if let Some(entity) = close_entity.upgrade() {
                entity.update(app, |this, cx| {
                    if this.download_confirmation.take().is_some() {
                        this.status = "Download cancelled; nothing was written".into();
                        cx.notify();
                    }
                });
            }
        })
        .width(px(470.0))
        .detail(format!("{}\n{}", request.url, request.content_type))
        .child(
            div()
                .text_sm()
                .child(format!("File name: {}", request.file_name)),
        )
        .child(
            div()
                .text_xs()
                .text_color(colors.warning)
                .child("Saving is explicit and stays inside the browser profile's downloads directory. The file is never executed. Servo 0.9 does not expose which link requested a download, so this browser can save text documents only; binary download attribution remains unsupported."),
        )
        .action(|close| {
            ely_core::buttons::Button::new("download-cancel", "Cancel")
                .on_click(move |_, window, cx| close(window, cx))
        });
        let save_entity = cx.entity().downgrade();
        dialog = dialog.action(move |close| {
            let save_confirmed = confirmed.clone();
            ely_core::buttons::Button::new("download-save", "Save document")
                .variant(ButtonVariant::Primary)
                .on_click(move |_, window, app| {
                    save_confirmed.set(true);
                    if let Some(entity) = save_entity.upgrade() {
                        entity.update(app, |this, cx| this.begin_confirmed_download(cx));
                    }
                    close(window, app);
                })
        });
        dialog.into_any_element()
    }

    fn render_menu(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let can_back = self
            .state
            .active_tab
            .and_then(|active| self.navigation_history.get(&active))
            .is_some_and(|(_, current)| *current > 0);
        let menu_max_h = (self.viewport_height - 52.0).clamp(120.0, 560.0);
        div()
            .absolute()
            .left(px(8.0))
            .top(px(44.0))
            .w(px(280.0))
            .max_h(px(menu_max_h))
            .id("browser-menu-scroll")
            .overflow_scroll()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.overlay)
            .shadow_lg()
            .p_1()
            .flex()
            .flex_col()
            .occlude()
            .child(
                self.menu_row(
                    "menu-back",
                    IconName::ArrowLeft,
                    "Back",
                    !can_back,
                    cx,
                    |this, _, cx| {
                        this.navigate_active_history(true);
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-reload",
                    IconName::RotateCw,
                    "Reload",
                    false,
                    cx,
                    |this, _, cx| {
                        this.reload_active_engine_tab();
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-reader",
                    IconName::BookOpen,
                    "Toggle local reader view",
                    false,
                    cx,
                    |this, _, cx| {
                        this.toggle_reader(cx);
                    },
                )
                .into_any_element(),
            )
            .child(div().h(px(1.0)).mx_2().my_1().bg(colors.border))
            .child(
                self.menu_row(
                    "menu-new-private",
                    IconName::Shield,
                    "New private window",
                    false,
                    cx,
                    |this, _, cx| {
                        this.spawn_window_process(&["--private", "--blank"]);
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-new-isolated-profile",
                    IconName::Shield,
                    "New separate-profile prototype",
                    self.private,
                    cx,
                    |this, _, cx| {
                        this.spawn_isolated_profile_window();
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-new-blank",
                    IconName::Plus,
                    "New blank window",
                    false,
                    cx,
                    |this, _, cx| {
                        this.spawn_window_process(&["--blank"]);
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .when(self.profile.state_read_only, |el| {
                el.child(
                    self.menu_row(
                        "menu-refresh-readonly-snapshot",
                        IconName::RotateCw,
                        "Refresh read-only snapshot from primary",
                        false,
                        cx,
                        |this, _, cx| {
                            this.readonly_local_mutations = false;
                            this.readonly_snapshot_checked = None;
                            if !this.refresh_readonly_snapshot(cx, true) {
                                this.status = "Primary snapshot is unavailable or empty".into();
                            }
                        },
                    )
                    .into_any_element(),
                )
            })
            .child(
                self.menu_row(
                    "menu-copy-url",
                    IconName::Copy,
                    "Copy current URL",
                    false,
                    cx,
                    |this, _, cx| {
                        this.copy_active_url(false, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-close-unpinned",
                    IconName::X,
                    "Close all unpinned tabs",
                    false,
                    cx,
                    |this, _, cx| {
                        this.close_all_unpinned(cx);
                    },
                )
                .into_any_element(),
            )
            .when(self.saveable_text_download.is_some(), |el| {
                el.child(
                    self.menu_row(
                        "menu-save-text",
                        IconName::Download,
                        "Save text document…",
                        false,
                        cx,
                        |this, _, cx| {
                            this.download_confirmation = this.saveable_text_download.take();
                            this.status =
                                "Review the explicit save confirmation for this text page".into();
                            cx.notify();
                        },
                    )
                    .into_any_element(),
                )
            })
            .child(div().h(px(1.0)).mx_2().my_1().bg(colors.border))
            .child(
                self.menu_row(
                    "menu-bookmark",
                    IconName::Star,
                    "Bookmark page",
                    false,
                    cx,
                    |this, _, cx| {
                        if let Some(active) = this.state.active_tab {
                            this.open_bookmark_editor_for_tab(active, cx);
                        }
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-pin",
                    IconName::Pin,
                    "Pin tab",
                    false,
                    cx,
                    |this, _, cx| {
                        if let Some(active) = this.state.active_tab {
                            this.state.toggle_pinned(active);
                            this.mark_state_dirty();
                        }
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-essential",
                    IconName::Sparkles,
                    "Mark essential",
                    false,
                    cx,
                    |this, _, cx| {
                        if let Some(active) = this.state.active_tab {
                            this.state.toggle_essential(active);
                            this.mark_state_dirty();
                        }
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(div().h(px(1.0)).mx_2().my_1().bg(colors.border))
            .child(
                self.menu_row(
                    "menu-new-empty-split",
                    IconName::Columns2,
                    "New empty split",
                    false,
                    cx,
                    |this, _, cx| {
                        this.new_empty_split(cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-pick-existing-split",
                    IconName::List,
                    "Pick existing tab for empty split…",
                    self.empty_split_candidates().is_empty(),
                    cx,
                    |this, _, cx| {
                        this.open_empty_split_picker(cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-split-h",
                    IconName::Columns2,
                    "Split horizontally",
                    false,
                    cx,
                    |this, _, cx| {
                        this.split_active_with_recent(SplitLayout::Horizontal, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-split-v",
                    IconName::Rows2,
                    "Split vertically",
                    false,
                    cx,
                    |this, _, cx| {
                        this.split_active_with_recent(SplitLayout::Vertical, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-split-grid",
                    IconName::LayoutGrid,
                    "Split grid",
                    false,
                    cx,
                    |this, _, cx| {
                        this.split_active_with_recent(SplitLayout::Grid, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-unsplit",
                    IconName::Square,
                    "Close split",
                    false,
                    cx,
                    |this, _, cx| {
                        this.unsplit_active(cx);
                    },
                )
                .into_any_element(),
            )
            .child(div().h(px(1.0)).mx_2().my_1().bg(colors.border))
            .child(
                self.menu_row(
                    "menu-history",
                    IconName::History,
                    "History",
                    false,
                    cx,
                    |this, _, cx| {
                        this.show_history = true;
                        this.show_downloads = false;
                        this.show_bookmarks = false;
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-bookmarks",
                    IconName::BookOpen,
                    "Bookmarks",
                    false,
                    cx,
                    |this, _, cx| {
                        this.show_bookmarks = true;
                        this.show_history = false;
                        this.show_downloads = false;
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-downloads",
                    IconName::Download,
                    "Downloads (text saves)",
                    false,
                    cx,
                    |this, _, cx| {
                        this.show_downloads = true;
                        this.show_history = false;
                        this.show_bookmarks = false;
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
            .child(div().h(px(1.0)).mx_2().my_1().bg(colors.border))
            .child(
                self.menu_row(
                    "menu-palette",
                    IconName::Command,
                    "Command palette",
                    false,
                    cx,
                    |this, window, cx| {
                        this.toggle_palette(window, cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-theme",
                    IconName::Moon,
                    "Toggle light/dark",
                    false,
                    cx,
                    |this, _, cx| {
                        this.toggle_theme(cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-compact",
                    IconName::PanelLeft,
                    "Compact mode",
                    false,
                    cx,
                    |this, _, cx| {
                        this.toggle_compact(cx);
                    },
                )
                .into_any_element(),
            )
            .child(
                self.menu_row(
                    "menu-settings",
                    IconName::Settings,
                    "Settings",
                    false,
                    cx,
                    |this, _, cx| {
                        this.show_settings = true;
                        cx.notify();
                    },
                )
                .into_any_element(),
            )
    }

    fn render_palette(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        // Cap the overlay inside short viewports: fixed top offset plus input, hint
        // and padding must leave the results area visible at 420px heights.
        let viewport_h = f32::from(window.viewport_size().height);
        let (top, palette_max_h) = palette_layout(viewport_h);
        let query = self.palette_input.read(cx).text().to_string();
        let results = self.state.search_tabs(&query);
        let result_count = results.len().min(12);
        let selection = self.palette_selection;
        // Centered responsively: the overlay fills the window and centers a column that
        // shrinks on narrow windows instead of being clipped by a fixed pixel offset.
        div()
            .absolute()
            .inset_0()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(top))
            .child(
                div()
                    .id("palette-backdrop")
                    .absolute()
                    .inset_0()
                    .bg(theme.colors.backdrop)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.show_palette = false;
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .w(gpui::relative(0.92))
                    .max_w(px(640.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(theme.colors.border)
                    .bg(theme.colors.overlay)
                    .shadow_lg()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(Input::new(&self.palette_input).size(ControlSize::Lg).clearable())
                    .child(
                        div()
                            .id("palette-results-scroll")
                            .max_h(px(palette_max_h))
                            .overflow_y_scroll()
                            .track_scroll(&self.palette_scroll)
                            .flex()
                            .flex_col()
                            .children(
                        results
                            .into_iter()
                            .take(12)
                            .enumerate()
                            .map(|(row, tab)| {
                                let id = tab.id;
                                let selected = selection == row + 1
                                    || (selection == 0 && row == 0);
                                div()
                                    .id(("palette-tab", uuid_key(&id.0)))
                                    .role(gpui::Role::Button)
                                    .aria_label(format!(
                                        "{} — {}",
                                        tab.display_title(),
                                        tab.url
                                    ))
                                    .tab_index(0)
                                    .focus_visible(|el| el.bg(theme.colors.hover))
                                    .px_3()
                                    .py_2()
                                    .min_h(px(45.0))
                                    .flex()
                                    .flex_col()
                                    .justify_center()
                                    .rounded_lg()
                                    .overflow_hidden()
                                    .when(selected, |el| el.bg(theme.colors.selection))
                                    .hover(|el| el.bg(theme.colors.hover))
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.select_tab(id, cx);
                                        this.show_palette = false;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .text_sm()
                                            .whitespace_nowrap()
                                            .child(tab.display_title().to_string()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(theme.colors.fg_muted)
                                            .whitespace_nowrap()
                                            .child(tab.url.clone()),
                                    )
                            })
                            .collect::<Vec<_>>(),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.fg_muted)
                            .child(if result_count == 0 {
                                "No open tab matches. Enter navigates or searches. Commands: new empty split; group [new] <name>, group rename <name>, group remove, ungroup.".to_string()
                            } else {
                                "Up/Down choose, Enter opens the selected tab, Escape closes. Commands: new empty split; group [new] <name>, group rename <name>, group remove, ungroup.".to_string()
                            }),
                    ),
            )
    }

    fn respond_permission(&mut self, allow: bool, cx: &mut Context<Self>) {
        if let Some((tab, feature, origin, request)) = self.permission_request.take() {
            let current_origin = self
                .state
                .tab(tab)
                .and_then(|tab| normalized_origin(&tab.url));
            if self.state.tab(tab).is_none() || current_origin.as_deref() != Some(origin.as_str()) {
                request.deny();
                self.status =
                    "Denied stale permission request after navigation or tab close".into();
                cx.notify();
                return;
            }
            if matches!(
                feature.as_str(),
                "camera" | "microphone" | "geolocation" | "notifications"
            ) {
                self.mark_state_dirty();
                self.state.set_permission_decision(
                    &origin,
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
                self.status = format!("Permission allowed for {origin}: {feature}");
            } else {
                request.deny();
                self.status = format!("Permission denied for {origin}: {feature}");
            }
        }
        cx.notify();
    }

    fn start_export(&mut self, cx: &mut Context<Self>) {
        let receiver = cx.prompt_for_new_path(&self.profile.root, Some("zen-export.json"));
        cx.spawn(async move |view, cx| {
            let chosen = receiver.await;
            let _ = view.update(cx, |this, cx| {
                match chosen {
                    Ok(Ok(Some(destination))) => {
                        match this.profile.export_user_data(&this.state, &destination) {
                            Ok(()) => {
                                this.status = format!(
                                    "Exported sanitized non-private data to {}",
                                    destination.display()
                                );
                            }
                            Err(error) => this.status = format!("Export failed: {error:#}"),
                        }
                    }
                    Ok(Ok(None)) => this.status = "Export cancelled; no file written".into(),
                    Ok(Err(error)) => this.status = format!("Export file dialog failed: {error}"),
                    Err(_) => this.status = "Export file dialog closed unexpectedly".into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn start_import(&mut self, cx: &mut Context<Self>) {
        self.status = "Opening file chooser; nothing imported yet".into();
        cx.notify();
        let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Choose a Zen export JSON or bookmarks HTML file".into()),
        });
        cx.spawn(async move |view, cx| {
            let chosen = receiver.await;
            let _ = view.update(cx, |this, cx| {
                match chosen {
                    Ok(Ok(Some(paths))) if !paths.is_empty() => {
                        let path = paths[0].clone();
                        match this.profile.stage_import(&path) {
                            Ok(staged) => {
                                this.import_confirmation = Some(ImportConfirmation {
                                    path,
                                    staged,
                                    import_settings: false,
                                });
                            }
                            Err(error) => this.status = format!("Import preview failed: {error:#}"),
                        }
                    }
                    Ok(Ok(Some(_))) | Ok(Ok(None)) => {
                        this.status = "Import cancelled; nothing changed".into()
                    }
                    Ok(Err(error)) => this.status = format!("Import file dialog failed: {error}"),
                    Err(_) => this.status = "Import file dialog closed unexpectedly".into(),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn confirm_import(&mut self, cx: &mut Context<Self>) {
        let Some(confirmation) = self.import_confirmation.take() else {
            return;
        };
        let added = self.profile.apply_import(
            &confirmation.staged,
            &mut self.state,
            ImportOptions {
                import_settings: confirmation.import_settings,
            },
        );
        self.status = format!(
            "Import complete: {added} new bookmarks added; duplicates and invalid entries skipped{}",
            if confirmation.import_settings {
                "; sanitized settings imported"
            } else {
                "; settings not imported"
            }
        );
        self.mark_state_dirty();
        cx.notify();
    }

    fn confirm_clear_data(&mut self, cx: &mut Context<Self>) {
        let Some(request) = self.clear_confirmation.take() else {
            return;
        };
        match request.kind.clone() {
            ClearRequestKind::Permissions => {
                let count = self.state.settings.permission_overrides.len();
                self.state.settings.permission_overrides.clear();
                self.status = format!("Reset {count} stored per-site permission decisions");
            }
            ClearRequestKind::ActiveSite(url) => {
                let requested = self
                    .engine
                    .as_ref()
                    .is_some_and(|engine| engine.clear_site_data_for_url(&url));
                self.status = if requested {
                    "Active site deletion requested; Servo exposes no completion/result callback"
                        .into()
                } else {
                    "No active HTTP site data could be targeted".into()
                };
            }
            ClearRequestKind::AllData => {
                let mut completed = Vec::new();
                if request.history {
                    let cutoff = match request.range {
                        ClearTimeRange::All => None,
                        ClearTimeRange::Day | ClearTimeRange::Hour => {
                            let seconds = if request.range == ClearTimeRange::Hour {
                                3600
                            } else {
                                24 * 3600
                            };
                            let now = SystemTime::now()
                                .duration_since(UNIX_EPOCH)
                                .map(|duration| duration.as_secs())
                                .unwrap_or(0);
                            Some(now.saturating_sub(seconds) as i64)
                        }
                    };
                    let removed = self.state.clear_history_since(cutoff);
                    completed.push(format!("{removed} history entries"));
                }
                if request.bookmarks {
                    let count = self.state.bookmarks.len();
                    self.state.bookmarks.clear();
                    completed.push(format!("{count} bookmarks"));
                }
                if request.permissions {
                    let count = self.state.settings.permission_overrides.len();
                    self.state.settings.permission_overrides.clear();
                    completed.push(format!("{count} permission decisions"));
                }
                self.state.normalize();
                let save_result = self.profile.save_session(&self.state);
                let site_message = if request.site_data {
                    if let Some(engine) = &self.engine {
                        engine.clear_site_data();
                        "; site cookies/storage/cache deletion requested (Servo exposes no completion result)"
                    } else {
                        "; engine unavailable, site data not cleared"
                    }
                } else {
                    ""
                };
                self.status = match save_result {
                    Ok(()) => format!(
                        "Cleared {} from browser state{site_message}",
                        if completed.is_empty() {
                            "no selected items".into()
                        } else {
                            completed.join(", ")
                        }
                    ),
                    Err(error) => format!(
                        "In-memory data cleared but persistence failed: {error:#}{site_message}"
                    ),
                };
            }
        }
        self.mark_state_dirty();
        cx.notify();
    }

    fn finish_crash_recovery(&mut self, restore: bool, cx: &mut Context<Self>) {
        if !restore {
            let tab_ids = self.state.tabs.iter().map(|tab| tab.id).collect::<Vec<_>>();
            if let Some(engine) = &mut self.engine {
                for id in &tab_ids {
                    engine.close_tab(*id);
                }
            }
            self.state.tabs.clear();
            self.state.closed.clear();
            self.state.split_groups.clear();
            self.state.active_tab = None;
            self.mark_state_dirty();
            self.frame_cache.clear();
            self.favicon_cache.clear();
            self.navigation_history.clear();
            self.pending_history_traversal.clear();
            self.pane_sizes.clear();
            self.pane_visibility.clear();
            self.embedder_controls.clear();
            self.pending_mouse_inputs.clear();
            let tab = self.state.new_tab("about:blank", self.private);
            self.create_engine_tab(tab, "about:blank");
            self.address
                .update(cx, |input, cx| input.set_text("about:blank", cx));
            self.status = "Started fresh after incomplete shutdown".into();
        } else {
            self.status = "Restored session after incomplete shutdown".into();
        }
        self.crash_recovery = false;
        self.mark_state_dirty();
        cx.notify();
    }

    fn render_crash_recovery(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(self.dialog_width(430.0)))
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
                            .child("Browser did not shut down cleanly"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.fg_muted)
                            .child("Restore the previous tabs or start with a clean tab. History, bookmarks and settings are kept either way."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("crash-start-fresh", "Start fresh")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.finish_crash_recovery(false, cx)
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new("crash-restore", "Restore session")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.finish_crash_recovery(true, cx)
                                    })),
                            ),
                    ),
            )
    }

    fn render_permission(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let feature = self
            .permission_request
            .as_ref()
            .map(|(_, feature, _, _)| feature.clone())
            .unwrap_or_default();
        let origin = self
            .permission_request
            .as_ref()
            .map(|(_, _, origin, _)| origin.clone())
            .unwrap_or_default();
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.34))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("permission-dialog")
                    .role(gpui::Role::Dialog)
                    .aria_label(format!("Allow {feature}?"))
                    .w(px(self.dialog_width(480.0)))
                    .max_h(px(self.dialog_max_height()))
                    .overflow_y_scroll()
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
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.fg_muted)
                            .child(format!("Requested by {origin}")),
                    )
                    .child(div().text_xs().text_color(theme.colors.fg_muted).child(
                        "Servo 0.9 reports only the top-level origin; exact iframe origin is unavailable. Escape or switching tabs denies the request.",
                    ))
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
                    ),
            )
    }

    fn render_clear_confirmation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let Some(request) = self.clear_confirmation.clone() else {
            return div().into_any_element();
        };
        let entity = cx.entity().downgrade();
        let mut content = Vec::new();
        let (title, warning) = match &request.kind {
            ClearRequestKind::AllData => (
                "Clear browser data?",
                "This cannot be undone. Choose exactly what to delete; bookmarks are not deleted unless selected.",
            ),
            ClearRequestKind::ActiveSite(_url) => (
                "Clear active site data?",
                "Cookies, local storage and session storage for the active site will be requested for deletion.",
            ),
            ClearRequestKind::Permissions => (
                "Reset per-site permissions?",
                "Stored allow/deny decisions for all sites will be removed. Future requests ask again.",
            ),
        };
        content.push(
            div()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .child(title)
                .into_any_element(),
        );
        content.push(
            div()
                .text_sm()
                .text_color(theme.colors.fg_muted)
                .child(warning)
                .into_any_element(),
        );
        if let ClearRequestKind::ActiveSite(url) = &request.kind {
            content.push(
                div()
                    .text_sm()
                    .text_color(theme.colors.warning)
                    .child(format!("Target page: {url}"))
                    .into_any_element(),
            );
        }
        if matches!(request.kind, ClearRequestKind::AllData) {
            let history_entity = entity.clone();
            content.push(
                Checkbox::new("clear-history", request.history)
                    .label("Browsing history")
                    .on_change(move |checked, _, app| {
                        if let Some(entity) = history_entity.upgrade() {
                            entity.update(app, |this, _| {
                                if let Some(request) = &mut this.clear_confirmation {
                                    request.history = checked;
                                }
                            });
                        }
                    })
                    .into_any_element(),
            );
            let bookmarks_entity = entity.clone();
            content.push(
                Checkbox::new("clear-bookmarks", request.bookmarks)
                    .label("Bookmarks (off by default)")
                    .on_change(move |checked, _, app| {
                        if let Some(entity) = bookmarks_entity.upgrade() {
                            entity.update(app, |this, _| {
                                if let Some(request) = &mut this.clear_confirmation {
                                    request.bookmarks = checked;
                                }
                            });
                        }
                    })
                    .into_any_element(),
            );
            let permissions_entity = entity.clone();
            content.push(
                Checkbox::new("clear-permissions", request.permissions)
                    .label("Per-site permission decisions")
                    .on_change(move |checked, _, app| {
                        if let Some(entity) = permissions_entity.upgrade() {
                            entity.update(app, |this, _| {
                                if let Some(request) = &mut this.clear_confirmation {
                                    request.permissions = checked;
                                }
                            });
                        }
                    })
                    .into_any_element(),
            );
            let site_entity = entity.clone();
            content.push(
                Checkbox::new("clear-site-data", request.site_data)
                    .label("Cookies, site storage and cache")
                    .on_change(move |checked, _, app| {
                        if let Some(entity) = site_entity.upgrade() {
                            entity.update(app, |this, _| {
                                if let Some(request) = &mut this.clear_confirmation {
                                    request.site_data = checked;
                                }
                            });
                        }
                    })
                    .into_any_element(),
            );
            let range_entity = entity.clone();
            let selected = match request.range {
                ClearTimeRange::All => "all",
                ClearTimeRange::Day => "day",
                ClearTimeRange::Hour => "hour",
            };
            content.push(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(div().text_sm().child("History time range"))
                    .child(
                        Select::new(
                            "clear-time-range",
                            vec![
                                Choice::new("all", "All time"),
                                Choice::new("day", "Last 24 hours"),
                                Choice::new("hour", "Last hour"),
                            ],
                        )
                        .selected(selected)
                        .size(ControlSize::Md)
                        .on_change(move |value, _, app| {
                            let range = match value.as_ref() {
                                "hour" => ClearTimeRange::Hour,
                                "day" => ClearTimeRange::Day,
                                _ => ClearTimeRange::All,
                            };
                            if let Some(entity) = range_entity.upgrade() {
                                entity.update(app, |this, _| {
                                    if let Some(request) = &mut this.clear_confirmation {
                                        request.range = range;
                                    }
                                });
                            }
                        }),
                    )
                    .into_any_element(),
            );
            content.push(
                div()
                    .text_xs()
                    .text_color(theme.colors.fg_muted)
                    .child("Time range applies to browser history. Servo site-data clearing is all-or-active-site and exposes no completion callback.")
                    .into_any_element(),
            );
        }
        content.push(
            div()
                .flex()
                .gap_2()
                .justify_end()
                .child(
                    ely_core::buttons::Button::new("clear-cancel", "Cancel").on_click(cx.listener(
                        |this, _, _, cx| {
                            this.clear_confirmation = None;
                            this.status = "Clear data cancelled; nothing changed".into();
                            cx.notify();
                        },
                    )),
                )
                .child(
                    ely_core::buttons::Button::new("clear-confirm", "Delete selected data")
                        .variant(ButtonVariant::Danger)
                        .on_click(cx.listener(|this, _, _, cx| this.confirm_clear_data(cx))),
                )
                .into_any_element(),
        );
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(520.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(theme.colors.border)
                    .bg(theme.colors.overlay)
                    .shadow_lg()
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .children(content),
            )
            .into_any_element()
    }

    fn confirm_manual_sleep(&mut self, cx: &mut Context<Self>) {
        let Some(id) = self.sleep_confirmation.take() else {
            return;
        };
        let (scroll_x, scroll_y) = self.sleep_confirmation_scroll.take().unwrap_or((0.0, 0.0));
        // Explicit user decision after being told page state will be lost: this is
        // the leave decision, so a beforeunload round trip is allowed for this tab.
        self.force_sleep.insert(id);
        self.manual_sleep.insert(id);
        self.complete_suspension(id, scroll_x, scroll_y);
        cx.notify();
    }

    fn cancel_manual_sleep(&mut self, cx: &mut Context<Self>) {
        if let Some(id) = self.sleep_confirmation.take() {
            self.suspension_blocked.insert(id);
            self.status = "Tab kept awake; nothing was discarded".into();
        }
        self.sleep_confirmation_scroll = None;
        cx.notify();
    }

    fn render_sleep_confirmation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(460.0))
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
                            .child("Sleep this tab anyway?"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.fg_muted)
                            .child("This page may hold unsaved form content, active media or other state that cannot be preserved. Sleeping it now discards that state; only the URL and scroll position are kept."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("sleep-cancel", "Keep awake")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.cancel_manual_sleep(cx);
                                    })),
                            )
                            .child(
                                ely_core::buttons::Button::new("sleep-confirm", "Sleep anyway")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.confirm_manual_sleep(cx);
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_unload_dialog(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(460.0))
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
                            .child("Leave this page?"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.fg_muted)
                            .child("The page asked to confirm before you leave; changes you made may not be saved."),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("unload-stay", "Stay").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        if let Some((_, request)) = this.unload_dialog.take() {
                                            request.deny();
                                        }
                                        this.status = "Stayed on page".into();
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                ely_core::buttons::Button::new("unload-leave", "Leave")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some((_, request)) = this.unload_dialog.take() {
                                            request.allow();
                                        }
                                        this.status = "Leaving page".into();
                                        cx.notify();
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    fn render_import_confirmation(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let Some(confirmation) = self.import_confirmation.as_ref() else {
            return div().into_any_element();
        };
        let entity = cx.entity().downgrade();
        let import_settings = confirmation.import_settings;
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.46))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(520.0))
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
                            .child("Import browser data?"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(theme.colors.fg_muted)
                            .child(format!(
                                "{}: {} valid bookmarks, {} valid history entries, {:.1} KiB. Duplicates, private entries, invalid URLs and oversized files are skipped or rejected.",
                                confirmation.staged.preview.format,
                                confirmation.staged.preview.bookmarks,
                                confirmation.staged.preview.history,
                                confirmation.staged.preview.bytes as f32 / 1024.0
                            )),
                    )
                    .when(confirmation.staged.preview.settings_present, |el| {
                        el.child(
                            Checkbox::new("import-settings", import_settings)
                                .label("Import sanitized settings (off by default)")
                                .on_change(move |checked, _, app| {
                                    if let Some(entity) = entity.upgrade() {
                                        entity.update(app, |this, _| {
                                            if let Some(confirmation) =
                                                &mut this.import_confirmation
                                            {
                                                confirmation.import_settings = checked;
                                            }
                                        });
                                    }
                                }),
                        )
                    })
                    .child(
                        div()
                            .text_xs()
                            .text_color(theme.colors.fg_muted)
                            .child(format!(
                                "Source: {} — sha256 {}… (staged copy; the file is never reread)",
                                confirmation.path.display(),
                                &confirmation.staged.digest[..16]
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_2()
                            .justify_end()
                            .child(
                                ely_core::buttons::Button::new("import-cancel", "Cancel").on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.import_confirmation = None;
                                        this.status = "Import cancelled; nothing changed".into();
                                        cx.notify();
                                    }),
                                ),
                            )
                            .child(
                                ely_core::buttons::Button::new("import-confirm", "Import previewed data")
                                    .variant(ButtonVariant::Primary)
                                    .on_click(cx.listener(|this, _, _, cx| this.confirm_import(cx))),
                            ),
                    ),
            )
            .into_any_element()
    }

    /// Takes exactly the control instance currently rendered to the user, bound by
    /// its unique id and owning tab — never "whatever happens to be first for the
    /// active tab" at click time, which could be a different dialog after a tab
    /// switch or queue change between render and click.
    fn take_presented_control(&mut self) -> Option<servo::EmbedderControl> {
        let (id, owner) = self.presented_control?;
        if self.state.active_tab != Some(owner) {
            return None;
        }
        let controls = self.embedder_controls.get_mut(&owner)?;
        let index = controls.iter().position(|owned| owned.id == id)?;
        let generation = self
            .tab_document_generation
            .get(&owner)
            .copied()
            .unwrap_or(0);
        if controls[index].generation != generation {
            return None;
        }
        self.presented_control = None;
        Some(controls.remove(index).control)
    }

    /// Refreshes which control is presented on screen and seeds the prompt input
    /// exactly once per control instance. Called from render, so the presented id
    /// always tracks what the user actually sees.
    fn update_presented_control(&mut self, cx: &mut Context<Self>) {
        let active = self.state.active_tab;
        let first = active.and_then(|active| {
            self.embedder_controls
                .get(&active)
                .and_then(|controls| controls.first())
                .map(|owned| (owned.id, owned.generation))
        });
        match (active, first) {
            (Some(owner), Some((id, generation))) => {
                self.presented_control = Some((id, owner));
                let is_prompt = self
                    .embedder_controls
                    .get(&owner)
                    .and_then(|controls| controls.first())
                    .is_some_and(|owned| {
                        matches!(
                            owned.control,
                            servo::EmbedderControl::SimpleDialog(servo::SimpleDialog::Prompt(_))
                        )
                    });
                if is_prompt && self.last_prompt_seeded != Some(id) {
                    if let Some(controls) = self.embedder_controls.get(&owner)
                        && let Some(owned) = controls.first()
                        && let servo::EmbedderControl::SimpleDialog(servo::SimpleDialog::Prompt(
                            prompt,
                        )) = &owned.control
                    {
                        let value = prompt.current_value().to_string();
                        self.prompt_input
                            .update(cx, |input, cx| input.set_text(value, cx));
                    }
                    self.last_prompt_seeded = Some(id);
                    self.prompt_focus_pending = Some(id);
                }
                let _ = generation;
            }
            _ => self.presented_control = None,
        }
    }

    fn respond_simple_dialog(&mut self, confirm: bool, cx: &mut Context<Self>) {
        let Some(servo::EmbedderControl::SimpleDialog(dialog)) = self.take_presented_control()
        else {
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
        if let Some(control) = self.take_presented_control() {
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

    fn render_controls(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        self.update_presented_control(cx);
        if let Some((id, _)) = self.presented_control
            && self.prompt_focus_pending == Some(id)
        {
            self.prompt_focus_pending = None;
            let focus = self.prompt_input.read(cx).focus().clone();
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
            });
        }
        let active = self.state.active_tab;
        let control = active
            .and_then(|active| self.embedder_controls.get(&active)?.first())
            .map(|owned| &owned.control);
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
                                .role(gpui::Role::MenuItem)
                                .aria_label(label.clone())
                                .when(enabled, |el| {
                                    el.tab_index(0)
                                        .focus_visible(|el| el.bg(colors.hover))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if enabled
                                                && let Some(servo::EmbedderControl::ContextMenu(
                                                    menu,
                                                )) = this.take_presented_control()
                                            {
                                                menu.select(action);
                                            }
                                            cx.notify();
                                        }))
                                })
                                .px_3()
                                .py_2()
                                .text_sm()
                                .when(!enabled, |el| el.opacity(0.45))
                                .hover(|el| el.bg(colors.hover))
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
                    .w(px(self.dialog_width(430.0)))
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
                                        .role(gpui::Role::ListBoxOption)
                                        .aria_label(label.clone())
                                        .when(!disabled, |el| {
                                            el.tab_index(0)
                                                .focus_visible(|el| el.bg(theme_colors.hover))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    if !disabled
                                                        && let Some(
                                                            servo::EmbedderControl::SelectElement(
                                                                mut select,
                                                            ),
                                                        ) = this.take_presented_control()
                                                    {
                                                        select.select(vec![id]);
                                                        select.submit();
                                                    }
                                                    cx.notify();
                                                }))
                                        })
                                        .px_3()
                                        .py_2()
                                        .text_sm()
                                        .when(disabled, |el| el.opacity(0.45))
                                        .hover(|el| el.bg(theme_colors.hover))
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
                    .w(px(self.dialog_width(360.0)))
                    .flex()
                    .flex_col()
                    .py_1()
                    .children(rows)
                    .into_any_element()
            }
            Some(servo::EmbedderControl::ColorPicker(picker)) => {
                let current = picker.current_color();
                div()
                    .w(px(self.dialog_width(360.0)))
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
                                            )) = this.take_presented_control()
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
                                    let presented = this.presented_control;
                                    let Some(servo::EmbedderControl::FilePicker(mut picker)) =
                                        this.take_presented_control()
                                    else {
                                        return;
                                    };
                                    // Authorization token for the detached chooser: the
                                    // response may only be submitted while the owning tab
                                    // still exists, is still on the same document
                                    // generation, and this request is still the in-flight
                                    // one. Tab switches alone do not invalidate, but
                                    // navigation, close and tab switches do.
                                    let Some((control_id, owner)) = presented else {
                                        picker.dismiss();
                                        return;
                                    };
                                    let generation = this
                                        .tab_document_generation
                                        .get(&owner)
                                        .copied()
                                        .unwrap_or(0);
                                    this.inflight_file_picker =
                                        Some((control_id, owner, generation));
                                    let receiver = cx.prompt_for_paths(gpui::PathPromptOptions {
                                        files: !picker.select_directory(),
                                        directories: picker.select_directory(),
                                        multiple: picker.allow_select_multiple(),
                                        prompt: Some("Choose file for web page".into()),
                                    });
                                    cx.spawn(async move |view, cx| {
                                        let outcome = receiver.await;
                                        let _ = view.update(cx, |this, _| {
                                            let authorized = this.inflight_file_picker
                                                == Some((control_id, owner, generation))
                                                && this.state.tab(owner).is_some()
                                                && this.state.active_tab == Some(owner)
                                                && this
                                                    .tab_document_generation
                                                    .get(&owner)
                                                    .copied()
                                                    .unwrap_or(0)
                                                    == generation;
                                            this.inflight_file_picker = None;
                                            if !authorized {
                                                picker.dismiss();
                                                this.status =
                                                    "Dismissed stale file chooser response".into();
                                                return;
                                            }
                                            match outcome {
                                                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                                                    picker.select(&paths);
                                                    picker.submit();
                                                }
                                                _ => picker.dismiss(),
                                            }
                                        });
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
        let menu_position = match control {
            Some(servo::EmbedderControl::ContextMenu(menu)) => Some((menu.position(), false)),
            Some(servo::EmbedderControl::SelectElement(select)) => Some((select.position(), true)),
            _ => None,
        }
        .map(|(rect, below_control)| {
            let (origin_x, origin_y) = self.content_origin();
            let pane = active.and_then(|active| self.panes.iter().find(|pane| pane.tab == active));
            let scale = window.scale_factor().max(0.01);
            let header_height = 0.0;
            let control_y = if below_control {
                rect.max.y as f32 + 4.0
            } else {
                rect.min.y as f32
            };
            (
                origin_x + pane.map_or(0.0, |pane| pane.x) + rect.min.x as f32 / scale,
                origin_y + pane.map_or(0.0, |pane| pane.y) + header_height + control_y / scale,
            )
        });
        let framed = div()
            .rounded_lg()
            .border_1()
            .border_color(colors.border)
            .bg(colors.overlay)
            .shadow_lg()
            .occlude()
            .child(content);
        if let Some((x, y)) = menu_position {
            div()
                .absolute()
                .inset_0()
                .child(div().absolute().left(px(x)).top(px(y)).child(framed))
        } else {
            div()
                .absolute()
                .inset_0()
                .flex()
                .items_center()
                .justify_center()
                .child(framed)
        }
    }

    /// Single owner of glance teardown: every exit path (close button, Escape,
    /// promote, split, replacement, opener close, workspace switch) goes through this
    /// so the ephemeral engine tab and its caches can never be orphaned.
    fn close_glance(&mut self) {
        if let Some(id) = self._glance.take() {
            if let Some(engine) = self.engine.as_mut() {
                engine.close_tab(id);
            }
            self.cleanup_view_state(id);
        }
        self.glance_url = None;
        self.glance_opener = None;
    }

    fn render_glance(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let viewport = window.viewport_size();
        // Fit inside the viewport first, then apply comfort bounds: on narrow or short
        // windows the glance shrinks below 420x300 instead of overflowing the screen.
        let (width, height) =
            glance_overlay_size(f32::from(viewport.width), f32::from(viewport.height));
        let scale = window.scale_factor();
        if let Some(glance_id) = self._glance {
            let size = (
                (width * scale).round().max(1.0) as u32,
                (height * scale).round().max(1.0) as u32,
            );
            let key = (size.0, size.1, (scale * 1000.0).round() as u32);
            if self.pane_sizes.get(&glance_id) != Some(&key) {
                self.pane_sizes.insert(glance_id, key);
                if let Some(engine) = &self.engine {
                    engine.resize(glance_id, dpi::PhysicalSize::new(size.0, size.1));
                    engine.set_scale(glance_id, scale);
                }
            }
        }
        let origin_x = (f32::from(viewport.width) - width) / 2.0;
        let origin_y = ((f32::from(viewport.height) - height - 44.0) / 2.0).max(12.0);
        let glance = self._glance;
        let image = glance.and_then(|id| self.frame_cache.get(&id).cloned());
        div()
            .absolute()
            .inset_0()
            .bg(theme.colors.backdrop)
            .occlude()
            .child(
                div()
                    .id("glance-backdrop")
                    .absolute()
                    .inset_0()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.close_glance();
                            cx.notify();
                        }),
                    ),
            )
            .child(
                div()
                    .absolute()
                    .left(px(origin_x))
                    .top(px(origin_y))
                    .w(px(width))
                    .h(px(height + 44.0))
                    .rounded_xl()
                    .border_1()
                    .border_color(theme.colors.border)
                    .bg(theme.colors.overlay)
                    .shadow_lg()
                    .overflow_hidden()
                    .occlude()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(44.0))
                            .px_2()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_1()
                                    .child(Self::button(
                                        "expand-glance",
                                        IconName::ExternalLink,
                                        "Open page",
                                        false,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(url) = this.glance_url.clone() {
                                                this.close_glance();
                                                // Promote opens the actual (post-redirect) page
                                                // in a new tab: the opener's own page is never
                                                // clobbered and an unrelated active tab is untouched.
                                                this.new_tab(&url, false, cx);
                                            }
                                        }),
                                    ))
                                    .child(Self::button(
                                        "split-glance",
                                        IconName::Columns2,
                                        "Open in split",
                                        false,
                                        cx.listener(|this, _, _, cx| {
                                            if let Some(url) = this.glance_url.clone() {
                                                this.close_glance();
                                                let source = this.state.active_tab;
                                                let glance_tab = this.new_tab(&url, false, cx);
                                                if let Some(source) = source {
                                                    if let Some(tab) = this.state.tab(source) {
                                                        let source_url = tab.url.clone();
                                                        this.create_engine_tab(source, &source_url);
                                                    }
                                                    if this
                                                        .state
                                                        .split_tabs(
                                                            vec![source, glance_tab],
                                                            SplitLayout::Horizontal,
                                                        )
                                                        .is_some()
                                                    {
                                                        this.status =
                                                            "Glance opened in split view".into();
                                                    } else {
                                                        this.status =
                                                            "Could not create split view".into();
                                                    }
                                                }
                                            }
                                        }),
                                    ))
                                    .child(Self::button(
                                        "close-glance",
                                        IconName::X,
                                        "Close glance",
                                        false,
                                        cx.listener(|this, _, _, cx| {
                                            this.close_glance();
                                            cx.notify();
                                        }),
                                    )),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .flex()
                                    .flex_col()
                                    .items_end()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::MEDIUM)
                                            .whitespace_nowrap()
                                            .overflow_hidden()
                                            .text_ellipsis()
                                            .child(
                                                self.glance_url
                                                    .as_deref()
                                                    .and_then(|url| {
                                                        servo::ServoUrl::parse(url).ok()
                                                    })
                                                    .and_then(|url| {
                                                        url.host_str().map(|host| host.to_string())
                                                    })
                                                    .unwrap_or_else(|| "Glance".into()),
                                            ),
                                    )
                                    .when_some(self.glance_url.clone(), |el, url| {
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
                            ),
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
                                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                    if let Some(id) = glance {
                                        window.focus(&this.web_focus.clone(), cx);
                                        let point =
                                            servo::WebViewPoint::Page(euclid::Point2D::new(
                                                f32::from(event.position.x) - origin_x,
                                                f32::from(event.position.y) - origin_y - 44.0,
                                            ));
                                        this.queue_mouse_input_and_flush(
                                            id,
                                            servo::InputEvent::MouseButton(
                                                servo::MouseButtonEvent::new(
                                                    servo::MouseButtonAction::Down,
                                                    servo::MouseButton::Primary,
                                                    point,
                                                ),
                                            ),
                                            window,
                                            cx,
                                        );
                                    }
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                                    if let Some(id) = glance {
                                        let point =
                                            servo::WebViewPoint::Page(euclid::Point2D::new(
                                                f32::from(event.position.x) - origin_x,
                                                f32::from(event.position.y) - origin_y - 44.0,
                                            ));
                                        this.queue_mouse_input_and_flush(
                                            id,
                                            servo::InputEvent::MouseButton(
                                                servo::MouseButtonEvent::new(
                                                    servo::MouseButtonAction::Up,
                                                    servo::MouseButton::Primary,
                                                    point,
                                                ),
                                            ),
                                            window,
                                            cx,
                                        );
                                    }
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                                    if let Some(id) = glance {
                                        let point =
                                            servo::WebViewPoint::Page(euclid::Point2D::new(
                                                f32::from(event.position.x) - origin_x,
                                                f32::from(event.position.y) - origin_y - 44.0,
                                            ));
                                        this.queue_mouse_input_and_flush(
                                            id,
                                            servo::InputEvent::MouseButton(
                                                servo::MouseButtonEvent::new(
                                                    servo::MouseButtonAction::Down,
                                                    servo::MouseButton::Secondary,
                                                    point,
                                                ),
                                            ),
                                            window,
                                            cx,
                                        );
                                    }
                                }),
                            )
                            .on_mouse_up(
                                MouseButton::Right,
                                cx.listener(move |this, event: &MouseUpEvent, window, cx| {
                                    if let Some(id) = glance {
                                        let point =
                                            servo::WebViewPoint::Page(euclid::Point2D::new(
                                                f32::from(event.position.x) - origin_x,
                                                f32::from(event.position.y) - origin_y - 44.0,
                                            ));
                                        this.queue_mouse_input_and_flush(
                                            id,
                                            servo::InputEvent::MouseButton(
                                                servo::MouseButtonEvent::new(
                                                    servo::MouseButtonAction::Up,
                                                    servo::MouseButton::Secondary,
                                                    point,
                                                ),
                                            ),
                                            window,
                                            cx,
                                        );
                                    }
                                }),
                            )
                            .on_mouse_move(cx.listener(
                                move |this, event: &MouseMoveEvent, window, cx| {
                                    if let Some(id) = glance {
                                        let point =
                                            servo::WebViewPoint::Page(euclid::Point2D::new(
                                                f32::from(event.position.x) - origin_x,
                                                f32::from(event.position.y) - origin_y - 44.0,
                                            ));
                                        this.queue_mouse_input_and_flush(
                                            id,
                                            servo::InputEvent::MouseMove(
                                                servo::MouseMoveEvent::new(point),
                                            ),
                                            window,
                                            cx,
                                        );
                                    }
                                },
                            ))
                            .on_scroll(cx.listener(move |this, event: &ScrollEvent, _, _| {
                                let Some(id) = glance else {
                                    return;
                                };
                                let point = servo::WebViewPoint::Page(euclid::Point2D::new(
                                    f32::from(event.position.x) - origin_x,
                                    f32::from(event.position.y) - origin_y - 44.0,
                                ));
                                let (x, y) = match event.delta {
                                    ScrollDelta::Pixels(delta) => {
                                        (f32::from(delta.x) as f64, f32::from(delta.y) as f64)
                                    }
                                    ScrollDelta::Lines(delta) => {
                                        (delta.x as f64 * 48.0, delta.y as f64 * 48.0)
                                    }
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
                                        id,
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
                                    this.wake_engine();
                                }
                            })),
                    ),
            )
    }

    fn render_address_suggestions(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let theme = cx.theme();
        let query = self.address_query.clone();
        let focused = self.address.read(cx).focus().is_focused(window);
        let matches = if focused {
            self.address_matches(&query)
        } else {
            Vec::new()
        };
        let rows = matches
            .iter()
            .enumerate()
            .map(|(index, (title, url))| {
                let row = index + 1;
                let selected = self.address_selection == row;
                let selected_url = url.clone();
                div()
                    .id(("address-suggestion", index))
                    .role(gpui::Role::ListBoxOption)
                    .aria_label(format!("{title} — {url}"))
                    .aria_selected(selected)
                    .tab_index(0)
                    .focus_visible(|el| el.bg(theme.colors.hover))
                    .h(px(44.0))
                    .px_3()
                    .flex()
                    .items_center()
                    .gap_3()
                    .bg(if selected {
                        theme.colors.active
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|el| el.bg(theme.colors.hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.address
                            .update(cx, |input, cx| input.set_text(selected_url.clone(), cx));
                        this.address_query.clear();
                        this.address_selection = 0;
                        this.navigate_active(&selected_url, cx);
                    }))
                    .child(
                        Icon::new(if url.starts_with("https://") {
                            IconName::Lock
                        } else {
                            IconName::Globe
                        })
                        .size(IconSize::Sm)
                        .color(theme.colors.fg_muted),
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
                                    .child(if title.is_empty() {
                                        url.clone()
                                    } else {
                                        title.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(theme.colors.fg_muted)
                                    .whitespace_nowrap()
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .child(url.clone()),
                            ),
                    )
                    .into_any_element()
            })
            .collect::<Vec<_>>();
        let width = (f32::from(window.viewport_size().width) - 96.0).clamp(360.0, 680.0);
        div()
            .absolute()
            .top(px(72.0))
            .left_1_2()
            .ml(px(-width / 2.0))
            .w(px(width))
            .rounded_lg()
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.overlay)
            .shadow_lg()
            .py_1()
            .occlude()
            .when(rows.is_empty(), |el| {
                el.child(
                    div()
                        .px_3()
                        .py_3()
                        .text_sm()
                        .text_color(theme.colors.fg_muted)
                        .child("Type a search or address"),
                )
            })
            .children(rows)
            .child(
                div()
                    .px_3()
                    .py_1()
                    .text_xs()
                    .text_color(theme.colors.fg_subtle)
                    .child("Enter opens the typed address · ↑↓ choose a suggestion"),
            )
    }

    fn render_notifications(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let items: Vec<_> = self
            .web_notifications
            .iter()
            .enumerate()
            .map(|(index, (title, body))| {
                div()
                    .w(px(self.dialog_width(360.0)))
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

    fn settings_select(
        &mut self,
        id: &'static str,
        label: &'static str,
        selected: &'static str,
        choices: Vec<(&'static str, &'static str)>,
        cx: &mut Context<Self>,
        apply: fn(&mut Self, &str, &mut Context<Self>),
    ) -> impl IntoElement {
        let entity = cx.entity().downgrade();
        div()
            .flex()
            .items_center()
            .justify_between()
            .gap_3()
            .child(div().text_sm().child(label))
            .child(
                Select::new(
                    id,
                    choices
                        .into_iter()
                        .map(|(value, label)| Choice::new(value, label)),
                )
                .selected(selected)
                .size(ControlSize::Md)
                .on_change(move |value, _, app| {
                    if let Some(entity) = entity.upgrade() {
                        entity.update(app, |this, cx| {
                            apply(this, value.as_ref(), cx);
                            this.mark_state_dirty();
                        });
                    }
                }),
            )
    }

    fn render_reader(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let Some(document) = self.reader_document.clone() else {
            return div().into_any_element();
        };
        let viewport = window.viewport_size();
        let reader_lines: Vec<String> =
            document.text.lines().map(|line| line.to_string()).collect();
        let width = (f32::from(viewport.width) - 32.0).clamp(180.0, 760.0);
        let height = (f32::from(viewport.height) - 32.0).clamp(160.0, 680.0);
        div()
            .absolute()
            .size_full()
            .occlude()
            .bg(gpui::black().opacity(0.32))
            .flex()
            .items_center()
            .justify_center()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                this.reader_document = None;
                cx.notify();
            }))
            .child(
                div()
                    .w(px(width))
                    .h(px(height))
                    .rounded_xl()
                    .border_1()
                    .border_color(colors.border)
                    .bg(colors.surface)
                    .shadow_lg()
                    .p_5()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        div()
                            .flex()
                            .items_start()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(colors.fg_muted)
                                            .child("LOCAL STRUCTURED READER"),
                                    )
                                    .child(
                                        div()
                                            .text_xl()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .child(document.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(colors.fg_muted)
                                            .child(format!(
                                                "Already loaded loopback page: {}{}",
                                                document.url,
                                                if document.truncated {
                                                    " · text truncated at 40,000 characters"
                                                } else {
                                                    ""
                                                }
                                            )),
                                    ),
                            )
                            .child(Self::button(
                                "close-reader",
                                IconName::X,
                                "Close reader",
                                false,
                                cx.listener(|this, _, _, cx| {
                                    this.reader_document = None;
                                    cx.notify();
                                }),
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.warning)
                            .child("Experimental text-only extraction; no network fetch, script execution or unsupported content is performed."),
                    )
                    .child(
                        div()
                            .id("reader-text-scroll")
                            .flex_1()
                            .overflow_y_scroll()
                            .pr_2()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .children(reader_lines.into_iter().map(|line| {
                                let empty = line.trim().is_empty();
                                div()
                                    .text_base()
                                    .text_color(colors.fg)
                                    .child(if empty { " ".to_string() } else { line })
                                    .into_any_element()
                            })),
                    ),
            )
            .into_any_element()
    }

    fn render_settings(&mut self, window: &Window, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = cx.theme().colors.clone();
        let settings = self.state.settings.clone();
        let settings_query = self.settings_query.trim().to_lowercase();
        let show_all_settings = settings_query.is_empty();
        let show_appearance = show_all_settings
            || ["appearance", "theme", "compact", "toolbar", "sidebar"]
                .iter()
                .any(|needle| {
                    needle.contains(settings_query.as_str()) || settings_query.contains(needle)
                });
        let show_browsing = show_all_settings
            || [
                "browsing", "search", "home", "glance", "restore", "ctrl", "sleep",
            ]
            .iter()
            .any(|needle| {
                needle.contains(settings_query.as_str()) || settings_query.contains(needle)
            });
        let show_privacy = show_all_settings
            || [
                "privacy",
                "security",
                "permission",
                "data",
                "export",
                "import",
                "clear",
            ]
            .iter()
            .any(|needle| {
                needle.contains(settings_query.as_str()) || settings_query.contains(needle)
            });
        let theme_selected = match settings.theme {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        };
        let glance_selected = match settings.glance_trigger {
            zen_state::GlanceTrigger::AltClick => "alt",
            zen_state::GlanceTrigger::CtrlClick => "ctrl",
            zen_state::GlanceTrigger::ShiftClick => "shift",
        };
        let compact_selected = match settings.compact {
            CompactMode::Off => "off",
            CompactMode::HideSidebar => "hide",
            CompactMode::HideBoth => "both",
            CompactMode::HideToolbar => "toolbar",
        };
        let search_selected = search_engine_choice_id(&settings.search_engine);
        let viewport = window.viewport_size();
        let viewport_w = f32::from(viewport.width);
        let viewport_h = f32::from(viewport.height);
        let settings_w = (viewport_w - 24.0).clamp(180.0, 880.0);
        let settings_h = (viewport_h - 24.0).clamp(180.0, 720.0);
        let settings_rail_width = if viewport_w < 640.0 {
            112.0
        } else {
            design::SETTINGS_RAIL_WIDTH
        };
        let settings_x = ((viewport_w - settings_w) / 2.0).max(12.0);
        let settings_y = ((viewport_h - settings_h) / 2.0).max(12.0);
        let mut permission_entries: Vec<_> = settings
            .permission_overrides
            .iter()
            .map(|(key, decision)| (key.clone(), *decision))
            .collect();
        permission_entries.sort_by(|a, b| a.0.cmp(&b.0));
        div()
            .absolute()
            .top(px(settings_y))
            .left(px(settings_x))
            .w(px(settings_w))
            .h(px(settings_h))
            .id("settings-panel")
            .overflow_y_scroll()
            .rounded_xl()
            .border_1()
            .border_color(colors.border)
            .bg(colors.surface)
            .shadow_lg()
            .py_4()
            .pr_4()
            .pl(px(settings_rail_width + 16.0))
            .flex()
            .flex_col()
            .gap_4()
            .occlude()
            .child(
                div()
                    .absolute()
                    .top(px(0.0))
                    .bottom(px(0.0))
                    .left(px(0.0))
                    .w(px(settings_rail_width))
                    .border_r_1()
                    .border_color(colors.border)
                    .bg(colors.sunken.opacity(0.55))
                    .p_4()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(Input::new(&self.settings_input).size(ControlSize::Sm))
                    .child(
                        div().pt_2().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(colors.fg_muted).child("GENERAL"),
                    )
                    .child(div().text_sm().child("Appearance"))
                    .child(div().text_sm().child("Browsing"))
                    .child(div().text_sm().child("Privacy & security"))
                    .child(
                        div().pt_2().text_xs().font_weight(gpui::FontWeight::SEMIBOLD).text_color(colors.fg_muted).child("LIMITATIONS"),
                    )
                    .child(
                        div().text_xs().text_color(colors.fg_muted).child("DRM, extensions, DevTools, containers and OS sandboxing are unsupported or blocked; nothing here enables them cosmetically."),
                    ),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(
                        div()
                            .text_lg()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(Self::button(
                        "close-settings",
                        IconName::X,
                        "Close settings",
                        false,
                        cx.listener(|this, _, _, cx| {
                            this.show_settings = false;
                            cx.notify();
                        }),
                    )),
            )
            .when(show_appearance, |el| {
                el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.fg_muted)
                            .child("APPEARANCE"),
                    )
                    .child(self.settings_select(
                        "settings-theme",
                        "Theme",
                        theme_selected,
                        vec![("system", "System"), ("light", "Light"), ("dark", "Dark")],
                        cx,
                        |this, value, cx| {
                            this.state.settings.theme = match value {
                                "light" => ThemeMode::Light,
                                "dark" => ThemeMode::Dark,
                                _ => ThemeMode::System,
                            };
                            this.apply_theme(cx);
                        },
                    ))
                    .child(self.settings_select(
                        "settings-compact",
                        "Compact mode",
                        compact_selected,
                        vec![
                            ("off", "Off"),
                            ("hide", "Hide sidebar"),
                            ("toolbar", "Hide toolbar"),
                            ("both", "Hide all"),
                        ],
                        cx,
                        |this, value, cx| {
                            this.state.settings.compact = match value {
                                "hide" => CompactMode::HideSidebar,
                                "toolbar" => CompactMode::HideToolbar,
                                "both" => CompactMode::HideBoth,
                                _ => CompactMode::Off,
                            };
                            cx.notify();
                        },
                    ))
                    .child(self.settings_select(
                        "settings-toolbar-layout",
                        "Toolbar layout",
                        if settings.expanded_toolbar { "expanded" } else { "single" },
                        vec![("single", "Single integrated toolbar"), ("expanded", "Expanded toolbar")],
                        cx,
                        |this, value, cx| {
                            this.state.settings.expanded_toolbar = value == "expanded";
                            this.mark_state_dirty();
                            cx.notify();
                        },
                    ))
                    .child(self.settings_select(
                        "settings-sidebar-side",
                        "Sidebar side",
                        if settings.sidebar_right { "right" } else { "left" },
                        vec![("left", "Left"), ("right", "Right")],
                        cx,
                        |this, value, cx| {
                            this.state.settings.sidebar_right = value == "right";
                            cx.notify();
                        },
                    )),
                )
            })
            .child(div().h(px(1.0)).bg(colors.border))
            .when(show_browsing, |el| {
                el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.fg_muted)
                            .child("BROWSING"),
                    )
                    .child(self.settings_select(
                        "settings-search",
                        "Search engine",
                        search_selected,
                        vec![
                            ("duckduckgo", "DuckDuckGo"),
                            ("google", "Google"),
                            ("bing", "Bing"),
                        ],
                        cx,
                        |this, value, cx| {
                            this.state.settings.search_engine = search_engine_template(value).into();
                            cx.notify();
                        },
                    ))
                    .child(self.settings_select(
                        "settings-home-page",
                        "Home / new tab",
                        match settings.home_page {
                            zen_state::HomePage::Blank => "blank",
                            zen_state::HomePage::LoopbackFixture => "fixture",
                        },
                        vec![
                            ("blank", "Blank local page"),
                            ("fixture", "Controlled loopback fixture"),
                        ],
                        cx,
                        |this, value, cx| {
                            this.state.settings.home_page = match value {
                                "fixture" => zen_state::HomePage::LoopbackFixture,
                                _ => zen_state::HomePage::Blank,
                            };
                            this.mark_state_dirty();
                            cx.notify();
                        },
                    ))
                    .child(self.settings_select(
                        "settings-glance-trigger",
                        "Glance trigger",
                        glance_selected,
                        vec![
                            ("shift", "Shift+Click"),
                            ("ctrl", "Ctrl+Click"),
                            ("alt", "Alt+Click"),
                        ],
                        cx,
                        |this, value, cx| {
                            this.state.settings.glance_trigger = match value {
                                "ctrl" => zen_state::GlanceTrigger::CtrlClick,
                                "alt" => zen_state::GlanceTrigger::AltClick,
                                _ => zen_state::GlanceTrigger::ShiftClick,
                            };
                            this.mark_state_dirty();
                            cx.notify();
                        },
                    ))
                    .child(self.settings_select(
                        "settings-restore",
                        "Restore session",
                        if settings.restore_session { "on" } else { "off" },
                        vec![("on", "On"), ("off", "Off")],
                        cx,
                        |this, value, cx| {
                            this.state.settings.restore_session = value == "on";
                            cx.notify();
                        },
                    ))
                    .child(self.settings_select(
                        "settings-ctrl-tab",
                        "Ctrl+Tab order",
                        if settings.ctrl_tab_recent { "recent" } else { "order" },
                        vec![("order", "Tab order"), ("recent", "Recent")],
                        cx,
                        |this, value, cx| {
                            this.state.settings.ctrl_tab_recent = value == "recent";
                            cx.notify();
                        },
                    ))
                    .child(self.settings_select(
                        "settings-hibernate",
                        "Sleep inactive tabs",
                        if settings.hibernate_inactive_tabs {
                            "on"
                        } else {
                            "off"
                        },
                        vec![("off", "Off"), ("on", "On")],
                        cx,
                        |this, value, cx| {
                            this.state.settings.hibernate_inactive_tabs = value == "on";
                            this.mark_state_dirty();
                            cx.notify();
                        },
                    ))
                    .child(
                        div()
                            .text_xs()
                            .text_color(colors.fg_muted)
                            .child(if settings.hibernate_inactive_tabs {
                                "On: inactive tabs beyond the most recent eight are closed and reloaded when selected. Reloading discards page state; unsaved site data may be lost."
                            } else {
                                "Off: background tabs stay fully loaded. Tabs restored as sleeping from a previous session stay asleep and load only when selected."
                            }),
                    ),
                )
            })
            .child(div().h(px(1.0)).bg(colors.border))
            .when(show_privacy, |el| {
                el.child(
                div()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(colors.fg_muted)
                            .child("PRIVACY & SECURITY"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .child(format!(
                                "Permissions ask before use; {} per-site decisions are stored. Each decision is scoped by feature and exact origin; remove one below to ask again.",
                                settings.permission_overrides.len()
                            )),
                    )
                    .when(!permission_entries.is_empty(), |el| {
                        el.child(
                            div()
                                .flex()
                                .flex_col()
                                .gap_1()
                                .children(permission_entries.into_iter().take(50).map(
                                    |(key, decision)| {
                                        let target_key = key.clone();
                                        div()
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .rounded_md()
                                            .border_1()
                                            .border_color(colors.border)
                                            .px_2()
                                            .py_1()
                                            .child(
                                                div()
                                                    .min_w_0()
                                                    .text_xs()
                                                    .overflow_hidden()
                                                    .text_ellipsis()
                                                    .child(key),
                                            )
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .child(
                                                        div().text_xs().text_color(colors.fg_muted).child(
                                                            match decision {
                                                                PermissionDecision::Allow => "Allow",
                                                                PermissionDecision::Deny => "Deny",
                                                                PermissionDecision::Ask => "Ask",
                                                            },
                                                        ),
                                                    )
                                                    .child(
                                                        ely_core::buttons::Button::new(
                                                            ("forget-permission", string_key(&target_key)),
                                                            "Forget",
                                                        )
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if this
                                                                    .state
                                                                    .settings
                                                                    .permission_overrides
                                                                    .remove(&target_key)
                                                                    .is_some()
                                                                {
                                                                    this.status = format!(
                                                                        "Forgot permission decision for {target_key}"
                                                                    );
                                                                    this.mark_state_dirty();
                                                                }
                                                                cx.notify();
                                                            },
                                                        )),
                                                    ),
                                            )
                                    },
                                )),
                        )
                    })
                    .child(
                        div()
                            .text_sm()
                            .text_color(colors.warning)
                            .child("Experimental engine security: content runs in separate processes by default; Servo Linux sandbox is opt-in and unstable here (memory profiler panic and missing sandboxed-process wait were reproduced). Not production-certified; do not enter real passwords or payment data."),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .gap_2()
                            .children([
                                ely_core::buttons::Button::new("clear-data", "Clear all data")
                                    .variant(ButtonVariant::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_confirmation = Some(ClearDataRequest::all_data());
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                                ely_core::buttons::Button::new("export-data", "Export data")
                                    .on_click(cx.listener(|this, _, _, cx| this.start_export(cx)))
                                    .into_any_element(),
                                ely_core::buttons::Button::new("import-data", "Import data")
                                    .on_click(cx.listener(|this, _, _, cx| this.start_import(cx)))
                                    .into_any_element(),
                                ely_core::buttons::Button::new("clear-site-data", "Clear active site")
                                    .variant(ButtonVariant::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(url) = this.state.active_tab().map(|tab| tab.url.clone())
                                            .filter(|url| url.starts_with("http://") || url.starts_with("https://"))
                                        {
                                            this.clear_confirmation = Some(ClearDataRequest::active_site(url));
                                        } else {
                                            this.status = "No active HTTP site data to clear".into();
                                        }
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                                ely_core::buttons::Button::new("reset-permissions", "Reset permissions")
                                    .variant(ButtonVariant::Danger)
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.clear_confirmation = Some(ClearDataRequest::permissions());
                                        cx.notify();
                                    }))
                                    .into_any_element(),
                            ]),
                    ),
                )
            })
    }
}

impl BrowserView {
    fn schedule_status_clear(&mut self, cx: &mut Context<Self>) {
        if self.status.is_empty() {
            self.status_clear_scheduled_for = None;
            return;
        }
        if self.status_clear_scheduled_for.as_ref() == Some(&self.status) {
            return;
        }
        let expected = self.status.clone();
        self.status_clear_scheduled_for = Some(expected.clone());
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_secs(5))
                .await;
            let _ = this.update(cx, |view, cx| {
                if view.status == expected {
                    view.status.clear();
                    view.status_clear_scheduled_for = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

impl Focusable for BrowserView {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.web_focus.clone()
    }
}

impl Render for BrowserView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.ensure_readonly_snapshot_poll(cx);
        self.schedule_status_clear(cx);
        self.system_dark = matches!(
            window.appearance(),
            gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
        );
        if let Some(blank) = self.empty_split_focus_pending.take()
            && self.state.active_tab == Some(blank)
            && self
                .state
                .tab(blank)
                .is_some_and(|tab| tab.url == "about:blank")
        {
            self.address.update(cx, |input, cx| input.set_text("", cx));
            let focus = self.address.read(cx).focus().clone();
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
            });
        }
        let (colors, font_family) = {
            let theme = cx.theme();
            (theme.colors.clone(), theme.font_family.clone())
        };
        self.viewport_width = f32::from(window.viewport_size().width);
        self.viewport_height = f32::from(window.viewport_size().height);
        let library_open = self.show_history || self.show_downloads || self.show_bookmarks;
        if library_open && !self.library_open_last {
            let focus = self.library_input.read(cx).focus().clone();
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
            });
        }
        self.library_open_last = library_open;
        if self.show_settings && !self.settings_open_last {
            let focus = self.settings_input.read(cx).focus().clone();
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
            });
        }
        self.settings_open_last = self.show_settings;
        if self.bookmark_editing.is_some() && self.bookmark_focus_pending {
            self.bookmark_focus_pending = false;
            let focus = self.bookmark_title_input.read(cx).focus().clone();
            window.defer(cx, move |window, cx| {
                window.focus(&focus, cx);
            });
        }
        let sidebar_visible = self.sidebar_layout_visible();
        let compact_overlay = self.sidebar_overlay_visible();
        let compact_edge = self.compact_edge_visible();
        let sidebar_right = self.state.settings.sidebar_right;
        let status_left = if sidebar_visible {
            self.sidebar_width() + 16.0
        } else {
            16.0
        };
        let content = div()
            .flex()
            .flex_row()
            .flex_1()
            .min_h_0()
            .when(sidebar_visible && !sidebar_right, |el| {
                el.child(self.render_sidebar(window, false, cx))
            })
            .child(self.render_web_content(window, cx))
            .when(sidebar_visible && sidebar_right, |el| {
                el.child(self.render_sidebar(window, false, cx))
            });
        let chrome_tint = self
            .state
            .workspaces
            .iter()
            .find(|workspace| workspace.id == self.state.active_workspace)
            .map(|workspace| Self::color_from_hex(&workspace.color, colors.accent))
            .unwrap_or(colors.accent);
        let browser =
            div()
                .size_full()
                .flex()
                .flex_col()
                .bg(Self::tint(colors.bg, chrome_tint, 0.035))
                .text_color(colors.fg)
                .font_family(font_family)
                .key_context("ZenBrowser")
                .track_focus(&self.web_focus)
                .on_key_down(cx.listener(|this, event: &KeyDownEvent, _, _| {
                    if Self::modifier_key(&event.keystroke) {
                        this.forward_key(&event.keystroke, true);
                    } else {
                        this.track_modifier_key(&event.keystroke, true);
                    }
                }))
                .on_key_up(cx.listener(|this, event: &KeyUpEvent, _, _| {
                    if Self::modifier_key(&event.keystroke) {
                        this.forward_key(&event.keystroke, false);
                    } else {
                        this.track_modifier_key(&event.keystroke, false);
                    }
                }))
                .on_action(cx.listener(|this, _: &NewTab, window, cx| {
                    this.new_tab_and_focus_address(window, cx);
                }))
                .on_action(cx.listener(|this, _: &CloseTab, _, cx| {
                    if let Some(active) = this.state.active_tab {
                        this.close_tab(active, cx);
                    }
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &ReopenTab, _, cx| this.reopen_tab(cx)))
                .on_action(cx.listener(|_, _: &CloseWindow, window, _| {
                    window.remove_window();
                }))
                .on_action(cx.listener(|this, _: &FocusAddress, window, cx| {
                    if this.compact_sidebar_hidden()
                        || matches!(
                            this.state.settings.compact,
                            CompactMode::HideToolbar | CompactMode::HideBoth
                        )
                        || this.web_fullscreen
                    {
                        if !this.show_palette {
                            this.toggle_palette(window, cx);
                        }
                    } else {
                        this.focus_address(window, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &AddressSuggestionUp, window, cx| {
                    this.step_address_selection(-1, window, cx)
                }))
                .on_action(cx.listener(|this, _: &AddressSuggestionDown, window, cx| {
                    this.step_address_selection(1, window, cx)
                }))
                .on_action(cx.listener(|this, _: &Reload, _, cx| {
                    this.reload_active_engine_tab();
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &Stop, _, cx| {
                    this.active_engine_call(|engine, id| {
                        engine.stop(id);
                    });
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &GoBack, _, cx| {
                    this.navigate_active_history(true);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &GoForward, _, cx| {
                    this.navigate_active_history(false);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &NextTab, _, cx| this.step_tab(1, cx)))
                .on_action(cx.listener(|this, _: &PreviousTab, _, cx| this.step_tab(-1, cx)))
                .on_action(cx.listener(|this, _: &CommandPalette, window, cx| {
                    this.toggle_palette(window, cx);
                }))
                .on_action(cx.listener(|this, _: &ToggleCompact, _, cx| this.toggle_compact(cx)))
                .on_action(cx.listener(|this, _: &ToggleTheme, _, cx| this.toggle_theme(cx)))
                .on_action(cx.listener(|this, _: &ToggleBookmark, _, cx| {
                    if let Some(active) = this.state.active_tab {
                        this.open_bookmark_editor_for_tab(active, cx);
                    }
                }))
                .on_action(cx.listener(|this, _: &MuteTabMedia, _, cx| {
                    if let Some(active) = this.state.active_tab {
                        let muted = this.state.tab(active).is_some_and(|tab| tab.muted);
                        this.set_tab_muted(active, !muted, cx);
                    }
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
                    this.requery_find_for_active_tab();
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
                .on_action(cx.listener(|this, _: &NewEmptySplit, _, cx| this.new_empty_split(cx)))
                .on_action(cx.listener(|this, _: &Unsplit, _, cx| this.unsplit_active(cx)))
                .on_action(cx.listener(|this, _: &TogglePin, _, cx| this.toggle_pin_active(cx)))
                .on_action(
                    cx.listener(|this, _: &CloseAllUnpinned, _, cx| this.close_all_unpinned(cx)),
                )
                .on_action(cx.listener(|this, _: &ToggleFloatingSidebar, _, cx| {
                    this.toggle_floating_sidebar(cx)
                }))
                .on_action(cx.listener(|this, _: &NextWorkspace, _, cx| this.step_workspace(1, cx)))
                .on_action(
                    cx.listener(|this, _: &PreviousWorkspace, _, cx| this.step_workspace(-1, cx)),
                )
                .on_action(cx.listener(|this, _: &SelectWorkspace1, _, cx| {
                    this.select_workspace_number(1, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace2, _, cx| {
                    this.select_workspace_number(2, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace3, _, cx| {
                    this.select_workspace_number(3, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace4, _, cx| {
                    this.select_workspace_number(4, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace5, _, cx| {
                    this.select_workspace_number(5, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace6, _, cx| {
                    this.select_workspace_number(6, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace7, _, cx| {
                    this.select_workspace_number(7, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace8, _, cx| {
                    this.select_workspace_number(8, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace9, _, cx| {
                    this.select_workspace_number(9, cx)
                }))
                .on_action(cx.listener(|this, _: &SelectWorkspace10, _, cx| {
                    this.select_workspace_number(10, cx)
                }))
                .on_action(
                    cx.listener(|this, _: &SelectTab1, _, cx| this.select_tab_number(1, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectTab2, _, cx| this.select_tab_number(2, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectTab3, _, cx| this.select_tab_number(3, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectTab4, _, cx| this.select_tab_number(4, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectTab5, _, cx| this.select_tab_number(5, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectTab6, _, cx| this.select_tab_number(6, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectTab7, _, cx| this.select_tab_number(7, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectTab8, _, cx| this.select_tab_number(8, false, cx)),
                )
                .on_action(
                    cx.listener(|this, _: &SelectLastTab, _, cx| {
                        this.select_tab_number(0, true, cx)
                    }),
                )
                .on_action(cx.listener(|this, _: &CopyUrl, _, cx| this.copy_active_url(false, cx)))
                .on_action(
                    cx.listener(|this, _: &CopyMarkdownUrl, _, cx| this.copy_active_url(true, cx)),
                )
                .on_action(cx.listener(|this, _: &ExpandGlance, _, cx| this.expand_glance(cx)))
                .on_action(cx.listener(|this, _: &NewPrivateWindow, _, cx| {
                    this.spawn_window_process(&["--private", "--blank"]);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &NewIsolatedProfileWindow, _, cx| {
                    this.spawn_isolated_profile_window();
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &NewBlankWindow, _, cx| {
                    this.spawn_window_process(&["--blank"]);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &NewLittleWindow, _, cx| {
                    this.spawn_window_process(&["--little", "--blank"]);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &OpenSettings, _, cx| {
                    this.show_settings = true;
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &FindNext, _, cx| {
                    this.find_step(false);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &FindPrevious, _, cx| {
                    this.find_step(true);
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &ClearRecentHistory, _, cx| {
                    this.clear_confirmation = Some(ClearDataRequest::all_data());
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &ShowBookmarks, _, cx| {
                    this.show_bookmarks = !this.show_bookmarks;
                    this.show_history = false;
                    this.show_downloads = false;
                    cx.notify();
                }))
                .on_action(cx.listener(|this, _: &ForceReload, _, cx| this.force_reload_active(cx)))
                .on_action(cx.listener(|this, _: &GoHome, _, cx| this.go_home(cx)))
                .on_action(cx.listener(|this, _: &ToggleReader, _, cx| this.toggle_reader(cx)))
                .on_action(cx.listener(|_, _: &ToggleWindowFullscreen, window, _| {
                    window.toggle_fullscreen();
                }))
                .on_action(cx.listener(|this, _: &CloseOverlays, window, cx| {
                    this.close_overlays(window, cx)
                }))
                .on_action(
                    cx.listener(|this, _: &ely_core::forms::Cancel, window, cx| {
                        this.close_overlays(window, cx)
                    }),
                )
                .on_drag_move(cx.listener(
                    |this, event: &DragMoveEvent<SidebarWidthDrag>, _, cx| {
                        let drag = event.drag(cx);
                        if drag.owner != cx.entity_id() {
                            return;
                        }
                        let along = event.event.position.x;
                        let anchor = match drag.anchor.get() {
                            Some(anchor) => anchor,
                            None => {
                                drag.anchor.set(Some(along));
                                along
                            }
                        };
                        let delta = f32::from(along - anchor);
                        let signed = if drag.right_sidebar { -delta } else { delta };
                        let width =
                            (drag.start_width + signed).clamp(SIDEBAR_MIN_WIDTH, SIDEBAR_MAX_WIDTH);
                        if (this.state.settings.sidebar_width - width).abs() > 0.5 {
                            this.state.settings.sidebar_width = width;
                            this.mark_state_dirty();
                            cx.notify();
                        }
                    },
                ))
                .when(self.content_unsandboxed, |el| {
                    let expanded = self.warning_expanded;
                    let warning_height = self.warning_strip_height();
                    let warning_text = self.security_warning_text(expanded);
                    el.child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .px_3()
                            .h(px(warning_height))
                            .overflow_hidden()
                            .bg(colors.warning.opacity(0.14))
                            .border_b_1()
                            .border_color(colors.warning.opacity(0.5))
                            .child(
                                Icon::new(IconName::TriangleAlert)
                                    .size(IconSize::Sm)
                                    .color(colors.warning),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .text_xs()
                                    .text_color(colors.fg)
                                    .child(warning_text),
                            )
                            .child(
                                Self::button(
                                    "toggle-security-details",
                                    if expanded {
                                        IconName::ChevronUp
                                    } else {
                                        IconName::ChevronDown
                                    },
                                    if expanded {
                                        "Hide complete safety details"
                                    } else {
                                        "Show complete safety details"
                                    },
                                    false,
                                    cx.listener(|this, _, _, cx| {
                                        this.warning_expanded = !this.warning_expanded;
                                        cx.notify();
                                    }),
                                )
                                .size(ControlSize::Sm),
                            ),
                    )
                })
                .when(self.horizontal_toolbar_visible(), |el| {
                    el.child(self.render_horizontal_toolbar(cx))
                })
                .child(content)
                .when(self.find_visible, |el| {
                    el.child(self.render_find_bar(window, cx))
                })
                .when(self.pane_layout_menu.is_some(), |el| {
                    el.child(self.render_pane_layout_menu_root(cx))
                })
                .when(self.split_picker_open, |el| {
                    el.child(self.render_split_picker(cx))
                })
                .when(compact_overlay, |el| {
                    let reveal_width = self.expanded_sidebar_width();
                    let warning_top = if self.content_unsandboxed {
                        self.warning_strip_height()
                    } else {
                        0.0
                    };
                    let toolbar_overlay =
                        matches!(self.state.settings.compact, CompactMode::HideBoth);
                    let overlay = div()
                        .absolute()
                        .top(px(
                            warning_top + if toolbar_overlay { TOOLBAR_HEIGHT } else { 0.0 }
                        ))
                        .bottom(px(0.0))
                        .when(!sidebar_right, |el| el.left(px(0.0)))
                        .when(sidebar_right, |el| el.right(px(0.0)))
                        .h_full()
                        .occlude()
                        .shadow_lg()
                        .child(self.render_sidebar(window, true, cx));
                    // Hidden-chrome hover exposes the same menu/navigation strip above
                    // the floating sidebar, matching the persistent chrome's controls.
                    let el = if toolbar_overlay {
                        el.child(
                            div()
                                .absolute()
                                .top(px(warning_top))
                                .left(px(0.0))
                                .right(px(0.0))
                                .h(px(TOOLBAR_HEIGHT))
                                .occlude()
                                .child(self.render_horizontal_toolbar(cx)),
                        )
                    } else {
                        el
                    };
                    // 180ms eased reveal; gpui collapses it to the static end state
                    // when App::reduce_motion is set.
                    el.child(
                        overlay.with_animation(
                            "compact-reveal",
                            Animation::new(std::time::Duration::from_millis(180))
                                .with_easing(ease_out_quint()),
                            move |el, t| {
                                let hidden_offset = (1.0 - t.clamp(0.0, 1.0)) * reveal_width;
                                if sidebar_right {
                                    el.right(px(-hidden_offset))
                                } else {
                                    el.left(px(-hidden_offset))
                                }
                            },
                        ),
                    )
                })
                .when(compact_edge && !compact_overlay, |el| {
                    el.child(
                        div()
                            .id("compact-sidebar-edge")
                            .absolute()
                            .top(px(if self.content_unsandboxed {
                                self.warning_strip_height()
                            } else {
                                0.0
                            }))
                            .bottom(px(0.0))
                            .when(!sidebar_right, |el| el.left(px(0.0)))
                            .when(sidebar_right, |el| el.right(px(0.0)))
                            .w(px(14.0))
                            .on_hover(cx.listener(|this, hovered, _, cx| {
                                if this.compact_hover != *hovered {
                                    this.compact_hover = *hovered;
                                    cx.notify();
                                }
                            }))
                            .child(
                                div()
                                    .absolute()
                                    .top(px(0.0))
                                    .bottom(px(0.0))
                                    .when(!sidebar_right, |el| el.left(px(0.0)))
                                    .when(sidebar_right, |el| el.right(px(0.0)))
                                    .w(px(2.0))
                                    .bg(colors.border),
                            ),
                    )
                })
                .when(
                    !self.status.is_empty() && !self.show_palette && !self.show_menu,
                    |el| {
                        el.child(
                            div()
                                .absolute()
                                .left(px(status_left))
                                .bottom(px(12.0))
                                .max_w(px(560.0))
                                .px_2()
                                .py_1()
                                .rounded_md()
                                .border_1()
                                .border_color(colors.border)
                                .bg(colors.overlay.opacity(0.94))
                                .text_sm()
                                .text_color(colors.fg)
                                .occlude()
                                .child(self.status.clone()),
                        )
                    },
                )
                .when(self.show_menu, |el| el.child(self.render_menu(cx)))
                .when(self.tab_menu.is_some(), |el| {
                    el.child(self.render_tab_menu(window, cx))
                })
                .when(self.workspace_menu.is_some(), |el| {
                    el.child(self.render_workspace_menu(window, cx))
                })
                .when(self.tab_renaming.is_some(), |el| {
                    el.child(self.render_tab_rename(cx))
                })
                .when(self.workspace_editing.is_some(), |el| {
                    el.child(self.render_workspace_rename(cx))
                })
                .when(self.workspace_create_open, |el| {
                    el.child(self.render_workspace_create(cx))
                })
                .when(self.workspace_delete_confirmation.is_some(), |el| {
                    el.child(self.render_workspace_delete_confirmation(cx))
                })
                .when(self.download_confirmation.is_some(), |el| {
                    el.child(self.render_download_confirmation(cx))
                })
                .when(
                    self.show_history || self.show_downloads || self.show_bookmarks,
                    |el| el.child(self.render_panel(window, cx)),
                )
                .when(self.bookmark_editing.is_some(), |el| {
                    el.child(self.render_bookmark_edit(cx))
                })
                .when(self.history_delete_confirmation.is_some(), |el| {
                    el.child(self.render_history_delete_confirmation(cx))
                })
                .when(self.show_palette, |el| {
                    el.child(self.render_palette(window, cx))
                })
                .when(self.reader_document.is_some(), |el| {
                    el.child(self.render_reader(window, cx))
                })
                .when(self.show_settings, |el| {
                    el.child(self.render_settings(window, cx))
                })
                .when(self.permission_request.is_some(), |el| {
                    el.child(self.render_permission(cx))
                })
                .when(self.clear_confirmation.is_some(), |el| {
                    el.child(self.render_clear_confirmation(cx))
                })
                .when(self.import_confirmation.is_some(), |el| {
                    el.child(self.render_import_confirmation(cx))
                })
                .when(self.unload_dialog.is_some(), |el| {
                    el.child(self.render_unload_dialog(cx))
                })
                .when(self.sleep_confirmation.is_some(), |el| {
                    el.child(self.render_sleep_confirmation(cx))
                })
                .when(
                    self.state
                        .active_tab
                        .and_then(|active| self.embedder_controls.get(&active))
                        .is_some_and(|controls| !controls.is_empty()),
                    |el| el.child(self.render_controls(window, cx)),
                )
                .when(self._glance.is_some(), |el| {
                    el.child(self.render_glance(window, cx))
                })
                .when(
                    self.address.read(cx).focus().is_focused(window)
                        && !self.address_query.trim().is_empty(),
                    |el| el.child(self.render_address_suggestions(window, cx)),
                )
                .when(!self.web_notifications.is_empty(), |el| {
                    el.child(self.render_notifications(cx))
                })
                .child(resize_handle(
                    "resize-top",
                    ResizeEdge::Top,
                    gpui::CursorStyle::ResizeUpDown,
                ))
                .child(resize_handle(
                    "resize-bottom",
                    ResizeEdge::Bottom,
                    gpui::CursorStyle::ResizeUpDown,
                ))
                .child(resize_handle(
                    "resize-left",
                    ResizeEdge::Left,
                    gpui::CursorStyle::ResizeLeftRight,
                ))
                .child(resize_handle(
                    "resize-right",
                    ResizeEdge::Right,
                    gpui::CursorStyle::ResizeLeftRight,
                ))
                .child(resize_handle(
                    "resize-top-left",
                    ResizeEdge::TopLeft,
                    gpui::CursorStyle::ResizeUpLeftDownRight,
                ))
                .child(resize_handle(
                    "resize-top-right",
                    ResizeEdge::TopRight,
                    gpui::CursorStyle::ResizeUpRightDownLeft,
                ))
                .child(resize_handle(
                    "resize-bottom-left",
                    ResizeEdge::BottomLeft,
                    gpui::CursorStyle::ResizeUpRightDownLeft,
                ))
                .child(resize_handle(
                    "resize-bottom-right",
                    ResizeEdge::BottomRight,
                    gpui::CursorStyle::ResizeUpLeftDownRight,
                ))
                .when(self.crash_recovery, |el| {
                    el.child(self.render_crash_recovery(cx))
                });
        FocusScope::new(&self.web_focus)
            .root()
            .size_full()
            .child(browser)
    }
}

fn uuid_key(uuid: &uuid::Uuid) -> u64 {
    u64::from_le_bytes(uuid.as_bytes()[..8].try_into().unwrap_or_default())
}

fn string_key(value: &str) -> u64 {
    // FNV-1a: stable element keys for string-identified entities such as tab groups.
    let mut hash = 0xcbf29ce484222325u64;
    for byte in value.as_bytes() {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x100000001b3);
    }
    hash
}

fn render_image(rgba: image::RgbaImage) -> Arc<RenderImage> {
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
        KeyBinding::new("ctrl-shift-w", CloseWindow, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-t", ReopenTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-l", FocusAddress, Some("ZenBrowser")),
        KeyBinding::new("alt-d", FocusAddress, Some("ZenBrowser")),
        KeyBinding::new("ctrl-k", FocusAddress, Some("ZenBrowser")),
        KeyBinding::new("ctrl-j", FocusAddress, Some("ZenBrowser")),
        KeyBinding::new("ctrl-r", Reload, Some("ZenBrowser")),
        KeyBinding::new("f5", Reload, Some("ZenBrowser")),
        KeyBinding::new("f11", ToggleWindowFullscreen, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-r", ForceReload, Some("ZenBrowser")),
        KeyBinding::new("ctrl-f5", ForceReload, Some("ZenBrowser")),
        KeyBinding::new("ctrl-.", Stop, Some("ZenBrowser")),
        KeyBinding::new("alt-left", GoBack, Some("ZenBrowser")),
        KeyBinding::new("alt-right", GoForward, Some("ZenBrowser")),
        KeyBinding::new("ctrl-[", GoBack, Some("ZenBrowser")),
        KeyBinding::new("ctrl-]", GoForward, Some("ZenBrowser")),
        KeyBinding::new("alt-home", GoHome, Some("ZenBrowser")),
        KeyBinding::new("ctrl-alt-r", ToggleReader, Some("ZenBrowser")),
        KeyBinding::new("ctrl-tab", NextTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-a", CommandPalette, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-p", NewPrivateWindow, Some("ZenBrowser")),
        KeyBinding::new("ctrl-alt-i", NewIsolatedProfileWindow, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-n", NewBlankWindow, Some("ZenBrowser")),
        KeyBinding::new("alt-l", NewLittleWindow, Some("ZenBrowser")),
        KeyBinding::new("ctrl-s", ToggleCompact, Some("ZenBrowser")),
        KeyBinding::new("ctrl-alt-s", ToggleFloatingSidebar, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-z", ToggleFloatingSidebar, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-d", ToggleBookmark, Some("ZenBrowser")),
        KeyBinding::new("ctrl-alt-p", TogglePin, Some("ZenBrowser")),
        KeyBinding::new("ctrl-m", MuteTabMedia, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-c", CopyUrl, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-o", ShowBookmarks, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-c", ToggleCompact, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-k", CloseAllUnpinned, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-alt-c", CopyMarkdownUrl, Some("ZenBrowser")),
        KeyBinding::new("ctrl-o", ExpandGlance, Some("ZenBrowser")),
        KeyBinding::new("ctrl-d", ToggleBookmark, Some("ZenBrowser")),
        KeyBinding::new("ctrl-b", ShowBookmarks, Some("ZenBrowser")),
        KeyBinding::new("ctrl-h", ShowHistory, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-h", ShowHistory, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-y", ShowDownloads, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-delete", ClearRecentHistory, Some("ZenBrowser")),
        KeyBinding::new("ctrl-,", OpenSettings, Some("ZenBrowser")),
        KeyBinding::new("ctrl-f", FindInPage, Some("ZenBrowser")),
        KeyBinding::new("ctrl-g", FindNext, Some("ZenBrowser")),
        KeyBinding::new("f3", FindNext, Some("ZenBrowser")),
        KeyBinding::new("ctrl-shift-g", FindPrevious, Some("ZenBrowser")),
        KeyBinding::new("shift-f3", FindPrevious, Some("ZenBrowser")),
        KeyBinding::new("ctrl-=", ZoomIn, Some("ZenBrowser")),
        KeyBinding::new("ctrl--", ZoomOut, Some("ZenBrowser")),
        KeyBinding::new("ctrl-0", ZoomReset, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-h", SplitHorizontal, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-v", SplitVertical, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-g", SplitGrid, Some("ZenBrowser")),
        KeyBinding::new("ctrl-*", NewEmptySplit, Some("ZenBrowser")),
        KeyBinding::new("alt-ctrl-u", Unsplit, Some("ZenBrowser")),
        KeyBinding::new("ctrl-alt-right", NextWorkspace, Some("ZenBrowser")),
        KeyBinding::new("ctrl-alt-left", PreviousWorkspace, Some("ZenBrowser")),
        KeyBinding::new("alt-1", SelectWorkspace1, Some("ZenBrowser")),
        KeyBinding::new("alt-2", SelectWorkspace2, Some("ZenBrowser")),
        KeyBinding::new("alt-3", SelectWorkspace3, Some("ZenBrowser")),
        KeyBinding::new("alt-4", SelectWorkspace4, Some("ZenBrowser")),
        KeyBinding::new("alt-5", SelectWorkspace5, Some("ZenBrowser")),
        KeyBinding::new("alt-6", SelectWorkspace6, Some("ZenBrowser")),
        KeyBinding::new("alt-7", SelectWorkspace7, Some("ZenBrowser")),
        KeyBinding::new("alt-8", SelectWorkspace8, Some("ZenBrowser")),
        KeyBinding::new("alt-9", SelectWorkspace9, Some("ZenBrowser")),
        KeyBinding::new("alt-0", SelectWorkspace10, Some("ZenBrowser")),
        KeyBinding::new("ctrl-1", SelectTab1, Some("ZenBrowser")),
        KeyBinding::new("ctrl-2", SelectTab2, Some("ZenBrowser")),
        KeyBinding::new("ctrl-3", SelectTab3, Some("ZenBrowser")),
        KeyBinding::new("ctrl-4", SelectTab4, Some("ZenBrowser")),
        KeyBinding::new("ctrl-5", SelectTab5, Some("ZenBrowser")),
        KeyBinding::new("ctrl-6", SelectTab6, Some("ZenBrowser")),
        KeyBinding::new("ctrl-7", SelectTab7, Some("ZenBrowser")),
        KeyBinding::new("ctrl-8", SelectTab8, Some("ZenBrowser")),
        KeyBinding::new("ctrl-9", SelectLastTab, Some("ZenBrowser")),
        KeyBinding::new("escape", CloseOverlays, Some("ZenBrowser")),
        KeyBinding::new("up", AddressSuggestionUp, Some("ElyInput")),
        KeyBinding::new("down", AddressSuggestionDown, Some("ElyInput")),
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
    use super::{
        ConnectionSecurity, MAX_PENDING_MOUSE_INPUTS, PendingMouseInputs, UnloadOutcome,
        address_matches_entries, base64_decode, choose_hibernation_candidates, clamped_menu_x,
        connection_security, download_content_type_is_browser_renderable,
        download_content_type_is_saveable_text, download_file_name, drain_coalesced_mouse_inputs,
        find_bar_width, find_response_applies, glance_overlay_size, history_is_private,
        inherited_private, keyboard_input_target, next_tab_candidate, palette_layout,
        parse_download_chunk_response, push_bounded_mouse_input, recent_workspace_tab_order,
        record_navigation_history, reduced_motion_from_signals, scroll_offset_for_url,
        search_engine_choice_id, search_engine_template, shifted_split_ratios,
        suspension_check_is_stale, unload_request_outcome, write_unique_download_atomic,
    };
    use std::collections::{HashMap, HashSet};

    use zen_engine::servo;
    use zen_state::BrowserState;

    #[test]
    fn reduced_motion_honors_env_and_gsettings_signals() {
        assert!(reduced_motion_from_signals(Some("1"), None));
        assert!(reduced_motion_from_signals(None, Some("false")));
        assert!(reduced_motion_from_signals(None, Some(" false\n")));
        assert!(!reduced_motion_from_signals(Some("0"), Some("true")));
        assert!(!reduced_motion_from_signals(None, None));
    }

    #[test]
    fn address_suggestions_require_a_query_and_include_open_tabs() {
        let mut state = BrowserState::default();
        let tab = state.new_tab("https://alpha.example/guide", false);
        if let Some(item) = state.tab_mut(tab) {
            item.title = "Alpha Guide".into();
        }
        state.bookmarks.push(zen_state::Bookmark::new(
            "https://beta.example/",
            "Beta Bookmark",
            "Bookmarks",
        ));
        assert!(
            address_matches_entries("a", &state.tabs, &state.bookmarks, &state.history).is_empty()
        );
        let matches =
            address_matches_entries("alpha", &state.tabs, &state.bookmarks, &state.history);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].1, "https://alpha.example/guide");
        let matches =
            address_matches_entries("beta", &state.tabs, &state.bookmarks, &state.history);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].1, "https://beta.example/");
        assert!(
            address_matches_entries("zzzz", &state.tabs, &state.bookmarks, &state.history)
                .is_empty()
        );
    }

    #[test]
    fn search_engine_choices_round_trip_without_corrupting_unknown_values() {
        assert_eq!(
            search_engine_template(search_engine_choice_id(
                "https://www.google.com/search?q=%s"
            )),
            "https://www.google.com/search?q=%s"
        );
        assert_eq!(
            search_engine_choice_id("https://www.bing.com/search?q=%s"),
            "bing"
        );
        assert_eq!(
            search_engine_choice_id("https://duckduckgo.com/?q=%s"),
            "duckduckgo"
        );
        assert_eq!(
            search_engine_choice_id("order"),
            "duckduckgo",
            "the old corrupted value must display a safe default"
        );
        assert_eq!(
            search_engine_template("order"),
            zen_state::DEFAULT_SEARCH_ENGINE
        );
        assert_eq!(
            search_engine_template("google"),
            "https://www.google.com/search?q=%s"
        );
        assert_eq!(
            search_engine_template("bing"),
            "https://www.bing.com/search?q=%s"
        );
    }

    #[test]
    fn ctrl_tab_recent_order_filters_live_tabs_and_appends_missing() {
        let a = zen_state::TabId::new();
        let b = zen_state::TabId::new();
        let c = zen_state::TabId::new();
        let gone = zen_state::TabId::new();
        assert_eq!(
            recent_workspace_tab_order(&[c, gone, a], &[a, b, c]),
            vec![c, a, b]
        );
        assert_eq!(next_tab_candidate(&[a, b, c], Some(a), 1), Some(b));
        assert_eq!(next_tab_candidate(&[a, b, c], Some(c), 1), Some(a));
        assert_eq!(next_tab_candidate(&[a, b, c], Some(a), -1), Some(c));
        assert_eq!(next_tab_candidate(&[], Some(a), 1), None);
        // Recent mode uses recency order rather than sidebar order.
        let recent = recent_workspace_tab_order(&[c, b, a], &[a, b, c]);
        assert_eq!(next_tab_candidate(&recent, Some(c), 1), Some(b));
    }

    #[test]
    fn download_text_types_and_renderable_types_are_distinct() {
        assert!(download_content_type_is_saveable_text(
            "text/plain; charset=utf-8"
        ));
        assert!(download_content_type_is_saveable_text("application/json"));
        assert!(!download_content_type_is_saveable_text(
            "application/octet-stream"
        ));
        assert!(download_content_type_is_browser_renderable("text/html"));
        assert!(download_content_type_is_browser_renderable("image/png"));
        assert!(!download_content_type_is_browser_renderable("text/plain"));
    }

    #[test]
    fn download_file_names_never_escape_the_download_directory() {
        assert_eq!(
            download_file_name("http://127.0.0.1/download.txt"),
            "download.txt"
        );
        assert_eq!(
            download_file_name("http://127.0.0.1/../../secret.bin"),
            "secret.bin"
        );
        assert_eq!(download_file_name("http://127.0.0.1/"), "download.txt");
        assert!(!download_file_name("http://127.0.0.1/a%2f..").contains('/'));
    }

    #[test]
    fn download_base64_decoder_round_trips_controlled_text() {
        assert_eq!(
            base64_decode("WmVuIGJyb3dzZXIgY29udHJvbGxlZCBkb3dubG9hZCBmaXh0dXJlLg==").unwrap(),
            b"Zen browser controlled download fixture."
        );
        assert!(base64_decode("not valid base64 !!!").is_err());
    }

    #[test]
    fn concurrent_download_writes_never_clobber_or_duplicate_paths() {
        let root = std::env::temp_dir().join(format!("zen-download-test-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&root).unwrap();
        let mut handles = Vec::new();
        for index in 0..8 {
            let root = root.clone();
            handles.push(std::thread::spawn(move || {
                write_unique_download_atomic(
                    &root,
                    "download.txt",
                    format!("payload-{index}").as_bytes(),
                )
                .unwrap()
            }));
        }
        let mut paths = Vec::new();
        let mut bodies = Vec::new();
        for handle in handles {
            let path = handle.join().unwrap();
            bodies.push(std::fs::read_to_string(&path).unwrap());
            paths.push(path);
        }
        assert_eq!(paths.len(), 8);
        assert_eq!(
            paths.iter().collect::<std::collections::HashSet<_>>().len(),
            8
        );
        for index in 0..8 {
            assert!(
                bodies
                    .iter()
                    .any(|body| body == &format!("payload-{index}"))
            );
        }
        assert_eq!(
            std::fs::read_dir(&root)
                .unwrap()
                .filter_map(Result::ok)
                .filter(|entry| entry.file_name().to_string_lossy().starts_with('.'))
                .count(),
            0
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn browser_owned_history_distinguishes_traversal_reload_and_new_commits() {
        let tab = zen_state::TabId::new();
        let mut history = HashMap::new();
        record_navigation_history(&mut history, tab, "http://local/one", false);
        record_navigation_history(&mut history, tab, "http://local/two", false);
        record_navigation_history(&mut history, tab, "http://local/two", false);
        assert_eq!(
            history.get(&tab),
            Some(&(
                vec!["http://local/one".into(), "http://local/two".into()],
                1
            ))
        );
        record_navigation_history(&mut history, tab, "http://local/one", true);
        assert_eq!(history.get(&tab).map(|(_, current)| *current), Some(0));
        record_navigation_history(&mut history, tab, "http://local/two", true);
        assert_eq!(history.get(&tab).map(|(_, current)| *current), Some(1));
        record_navigation_history(&mut history, tab, "http://local/one", true);
        record_navigation_history(&mut history, tab, "http://local/three", false);
        assert_eq!(
            history.get(&tab),
            Some(&(
                vec!["http://local/one".into(), "http://local/three".into()],
                1
            ))
        );
    }

    #[test]
    fn security_indicator_does_not_claim_validated_https() {
        assert_eq!(
            connection_security("https://example.test"),
            ConnectionSecurity::HttpsUnknown
        );
        assert_eq!(
            connection_security("http://example.test"),
            ConnectionSecurity::HttpInsecure
        );
        assert_eq!(
            connection_security("http://127.0.0.1:8123/fixture.html"),
            ConnectionSecurity::HttpLoopback
        );
        assert_eq!(
            connection_security("http://localhost:8123/fixture.html"),
            ConnectionSecurity::HttpLoopback
        );
        assert_eq!(
            connection_security("http://[::1]:8123/fixture.html"),
            ConnectionSecurity::HttpLoopback
        );
        assert_eq!(
            connection_security("about:blank"),
            ConnectionSecurity::NonNetwork
        );
    }

    #[test]
    fn private_inheritance_and_unregistered_history_rules() {
        let mut state = BrowserState::default();
        let normal = state.new_tab("https://normal.test", false);
        let private = state.new_tab("https://private.test", true);
        assert!(!inherited_private(&state, normal, false));
        assert!(inherited_private(&state, private, false));
        assert!(inherited_private(&state, normal, true));
        assert!(!history_is_private(&state, normal, false));
        assert!(history_is_private(&state, private, false));
        assert!(history_is_private(&state, zen_state::TabId::new(), false));
        assert!(history_is_private(&state, normal, true));
    }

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

    #[test]
    fn keyboard_input_prefers_open_glance_over_opener_tab() {
        let opener = zen_state::TabId::new();
        let glance = zen_state::TabId::new();
        assert_eq!(
            keyboard_input_target(Some(glance), Some(opener)),
            Some(glance)
        );
        assert_eq!(keyboard_input_target(None, Some(opener)), Some(opener));
        assert_eq!(keyboard_input_target(Some(glance), None), Some(glance));
        assert_eq!(keyboard_input_target(None, None), None);
    }

    #[test]
    fn mouse_input_queue_is_bounded_and_preserves_click_order() {
        let tab = zen_state::TabId::new();
        let point = servo::WebViewPoint::Page(euclid::Point2D::new(0.0, 0.0));
        let click = || {
            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                servo::MouseButtonAction::Down,
                servo::MouseButton::Primary,
                point,
            ))
        };
        let movement = || servo::InputEvent::MouseMove(servo::MouseMoveEvent::new(point));
        let mut queue = PendingMouseInputs::new();
        queue.push_back((tab, click()));
        for _ in 0..MAX_PENDING_MOUSE_INPUTS {
            push_bounded_mouse_input(&mut queue, tab, movement());
        }
        assert_eq!(queue.len(), MAX_PENDING_MOUSE_INPUTS);
        assert!(matches!(
            queue.front().map(|(_, event)| event),
            Some(servo::InputEvent::MouseButton(_))
        ));
        push_bounded_mouse_input(&mut queue, tab, click());
        let clicks = queue
            .iter()
            .filter(|(_, event)| matches!(event, servo::InputEvent::MouseButton(_)))
            .count();
        assert_eq!(clicks, 2);
    }

    #[test]
    fn hibernation_policy_keeps_recent_live_background_tabs() {
        let tabs: Vec<_> = (0..12).map(|_| zen_state::TabId::new()).collect();
        let live = tabs.iter().copied().collect();
        let visible = [tabs[0], tabs[3], tabs[4], tabs[5]].into_iter().collect();
        let excluded = [tabs[1]].into_iter().collect();
        let candidates = choose_hibernation_candidates(&tabs, &live, &visible, &excluded, 2);
        assert_eq!(
            candidates,
            vec![tabs[6], tabs[7], tabs[8], tabs[9], tabs[10], tabs[11]]
        );
    }

    #[test]
    fn hibernation_policy_ignores_closed_or_suspended_tabs() {
        let tabs: Vec<_> = (0..5).map(|_| zen_state::TabId::new()).collect();
        let live = [tabs[0], tabs[1], tabs[3]].into_iter().collect();
        let visible = HashSet::new();
        let excluded = HashSet::new();
        let candidates = choose_hibernation_candidates(&tabs, &live, &visible, &excluded, 1);
        assert_eq!(candidates, vec![tabs[1], tabs[3]]);
    }

    #[test]
    fn consecutive_mouse_movement_coalesces_without_crossing_clicks() {
        let tab = zen_state::TabId::new();
        let point = servo::WebViewPoint::Page(euclid::Point2D::new(0.0, 0.0));
        let movement = || servo::InputEvent::MouseMove(servo::MouseMoveEvent::new(point));
        let click = || {
            servo::InputEvent::MouseButton(servo::MouseButtonEvent::new(
                servo::MouseButtonAction::Down,
                servo::MouseButton::Primary,
                point,
            ))
        };
        let mut queue = PendingMouseInputs::new();
        queue.push_back((tab, movement()));
        queue.push_back((tab, movement()));
        queue.push_back((tab, click()));
        queue.push_back((tab, movement()));
        queue.push_back((tab, movement()));
        let drained = drain_coalesced_mouse_inputs(&mut queue);
        assert_eq!(drained.len(), 3);
        assert!(matches!(&drained[0].1, servo::InputEvent::MouseMove(_)));
        assert!(matches!(&drained[1].1, servo::InputEvent::MouseButton(_)));
        assert!(matches!(&drained[2].1, servo::InputEvent::MouseMove(_)));
        assert!(queue.is_empty());
    }

    #[test]
    fn scroll_offset_applies_only_to_exact_url() {
        let stored = (100.0, 240.0, "http://a.test/page".to_string());
        assert_eq!(
            scroll_offset_for_url(Some(&stored), Some("http://a.test/page")),
            Some((100.0, 240.0))
        );
        assert_eq!(
            scroll_offset_for_url(Some(&stored), Some("http://a.test/other")),
            None
        );
        assert_eq!(scroll_offset_for_url(Some(&stored), None), None);
        assert_eq!(
            scroll_offset_for_url(None, Some("http://a.test/page")),
            None
        );
    }

    #[test]
    fn unload_consent_is_scoped_to_one_close_attempt() {
        // Consent only applies while its own close is in flight.
        assert_eq!(
            unload_request_outcome(true, true),
            UnloadOutcome::AllowConfirmedClose
        );
        // A hibernation close without consent is denied so the tab stays live.
        assert_eq!(
            unload_request_outcome(false, true),
            UnloadOutcome::DenyHibernationClose
        );
        // Stale consent after the close finished must never auto-allow an
        // unrelated future beforeunload: the request stays interactive.
        assert_eq!(
            unload_request_outcome(true, false),
            UnloadOutcome::Interactive
        );
        assert_eq!(
            unload_request_outcome(false, false),
            UnloadOutcome::Interactive
        );
    }

    #[test]
    fn suspension_check_staleness_covers_toggle_activation_and_navigation() {
        // Fresh check: same epoch, same URL, feature enabled.
        assert!(!suspension_check_is_stale(
            true,
            7,
            7,
            Some("https://a.test"),
            "https://a.test"
        ));
        // Opt-in turned off mid-check.
        assert!(suspension_check_is_stale(
            false,
            7,
            7,
            Some("https://a.test"),
            "https://a.test"
        ));
        // Tab activation/split/unsplit bumped the visibility epoch.
        assert!(suspension_check_is_stale(
            true,
            8,
            7,
            Some("https://a.test"),
            "https://a.test"
        ));
        // Navigation changed the URL.
        assert!(suspension_check_is_stale(
            true,
            7,
            7,
            Some("https://b.test"),
            "https://a.test"
        ));
        // Tab closed entirely.
        assert!(suspension_check_is_stale(
            true,
            7,
            7,
            None,
            "https://a.test"
        ));
    }

    #[test]
    fn download_chunk_response_requires_a_valid_advancing_boundary() {
        assert_eq!(
            parse_download_chunk_response("E128:AAAA").expect("valid chunk"),
            (128, "AAAA")
        );
        assert!(parse_download_chunk_response("AAAA").is_err());
        assert!(parse_download_chunk_response("X128:AAAA").is_err());
        assert!(parse_download_chunk_response("Eabc:AAAA").is_err());
    }

    #[test]
    fn palette_layout_stays_inside_short_viewports() {
        let (top, max_h) = palette_layout(420.0);
        assert!(
            top + max_h + 150.0 <= 420.0 + 1.0,
            "420px: top {top} max_h {max_h}"
        );
        assert!(max_h >= 90.0);
        let (top_wide, max_wide) = palette_layout(900.0);
        assert_eq!(top_wide, 72.0);
        assert!(max_wide <= 320.0);
        let (_, max_tiny) = palette_layout(320.0);
        assert!(
            max_tiny >= 90.0,
            "tiny viewport keeps a usable results area"
        );
    }

    #[test]
    fn clamped_menu_x_never_overflows_right_edge() {
        // Rightmost narrow pane on a small viewport: menu must shift left, not clip.
        let x = clamped_menu_x(620.0, 80.0, 168.0, 700.0, 4.0);
        assert!(x + 168.0 <= 700.0 - 4.0 + 0.01, "x {x}");
        // Normal wide pane keeps right alignment.
        let wide = clamped_menu_x(200.0, 500.0, 168.0, 1280.0, 4.0);
        assert!((wide - (700.0 - 168.0 - 4.0)).abs() < 0.01);
        // Extremely narrow pane clamps to the left margin instead of negative coords.
        let tiny = clamped_menu_x(4.0, 40.0, 168.0, 200.0, 4.0);
        assert!(tiny >= 4.0);
        assert!(tiny + 168.0 <= 200.0 - 4.0 + 0.01);
    }

    #[test]
    fn glance_overlay_size_stays_inside_narrow_and_short_viewports() {
        let (w, h) = glance_overlay_size(1280.0, 900.0);
        assert_eq!((w, h), (1024.0, 648.0));
        let (w, h) = glance_overlay_size(360.0, 300.0);
        assert!(w <= 360.0, "width {w} overflows 360 viewport");
        assert!(h + 34.0 <= 300.0 + 1.0, "height {h} overflows 300 viewport");
        let (w, h) = glance_overlay_size(800.0, 600.0);
        assert!(w <= 800.0 && h + 34.0 <= 600.0 + 1.0);
    }

    #[test]
    fn find_bar_width_clamps_to_viewport() {
        assert_eq!(find_bar_width(1280.0), 420.0);
        assert_eq!(find_bar_width(300.0), 252.0);
        assert_eq!(find_bar_width(200.0), 180.0);
    }

    #[test]
    fn find_response_fencing_rejects_stale_generation_and_inactive_tab() {
        let tab = zen_state::TabId::new();
        let other = zen_state::TabId::new();
        assert!(find_response_applies(7, 7, tab, Some(tab)));
        assert!(!find_response_applies(6, 7, tab, Some(tab)));
        assert!(!find_response_applies(7, 7, tab, Some(other)));
        assert!(!find_response_applies(7, 7, tab, None));
        assert!(!find_response_applies(0, u64::MAX, tab, Some(tab)));
    }
}
