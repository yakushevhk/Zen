use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, TaskExt, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, actions, px, size,
};
use zen_profiles::Profile;
use zen_state::BrowserState;
use zen_ui::{BrowserView, bind_keys};

actions!(zen_app, [Quit, NewWindow]);

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(index) = args.iter().position(|arg| arg == "--content-process") {
        if let Some(token) = args.get(index + 1) {
            servo::run_content_process(token.clone());
        }
        return Ok(());
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let private = args.iter().any(|arg| arg == "--private");
    let blank = args.iter().any(|arg| arg == "--blank");
    let little = args.iter().any(|arg| arg == "--little");
    let benchmark_tabs = args
        .iter()
        .position(|arg| arg == "--benchmark-tabs")
        .and_then(|index| args.get(index + 1))
        .and_then(|value| value.parse::<usize>().ok())
        .unwrap_or(0);
    let initial_url = args
        .iter()
        .enumerate()
        .skip(1)
        .filter(|(index, arg)| {
            !arg.starts_with('-')
                && !args
                    .get(index.saturating_sub(1))
                    .is_some_and(|previous| previous == "--benchmark-tabs")
        })
        .map(|(_, arg)| arg.clone())
        .next();
    let (profile, _profile_lock) = if private {
        (Profile::private()?, None)
    } else {
        let (profile, lock) = Profile::open_owned("default")?;
        (profile, Some(lock))
    };
    let crashed = profile.mark_started().unwrap_or(false);
    let state = if !private {
        profile.load_session()?.unwrap_or_default()
    } else {
        BrowserState::default()
    };
    let mut state = prepare_launch_state(state, initial_url, private);
    if blank {
        state.tabs.clear();
        state.active_tab = None;
        state.closed.clear();
        state.split_groups.clear();
    }
    let preload_tabs = benchmark_tabs > 0;
    if preload_tabs {
        let url = state
            .tabs
            .last()
            .map(|tab| tab.url.clone())
            .unwrap_or_else(|| "about:blank".into());
        state.tabs.clear();
        state.active_tab = None;
        for _ in 0..benchmark_tabs {
            state.new_tab(&url, private);
        }
        state.active_tab = state.tabs.last().map(|tab| tab.id);
    }

    gpui_platform::application()
        .with_assets(ely_core::Assets)
        .run(move |cx: &mut App| {
            if let Err(error) = ely_core::init(cx) {
                log::error!("ely init failed: {error:#}");
                cx.quit();
                return;
            }
            cx.set_reduce_motion(zen_ui::detect_reduced_motion());
            zen_ui::install_theme(cx);
            bind_keys(cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-q", Quit, None),
                KeyBinding::new("ctrl-n", NewWindow, None),
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_action(move |_: &NewWindow, _| match std::env::current_exe() {
                Ok(exe) => {
                    let mut command = std::process::Command::new(exe);
                    if private {
                        command.arg("--private");
                    }
                    if let Err(error) = command.spawn() {
                        log::error!("failed to spawn additional window process: {error:#}");
                    }
                }
                Err(error) => log::error!("failed to locate browser executable: {error:#}"),
            });
            cx.set_menus(vec![
                Menu {
                    name: "Zen Rust (experimental)".into(),
                    items: vec![
                        MenuItem::action("New Window", NewWindow),
                        MenuItem::separator(),
                        MenuItem::action("Quit", Quit),
                    ],
                    disabled: false,
                },
                Menu {
                    name: "View".into(),
                    items: vec![
                        MenuItem::action("Reload", zen_ui::Reload),
                        MenuItem::action("Find in Page", zen_ui::FindInPage),
                        MenuItem::action("Compact Mode", zen_ui::ToggleCompact),
                    ],
                    disabled: false,
                },
            ]);
            cx.on_window_closed(|cx, _| {
                if cx.windows().is_empty() {
                    cx.quit();
                }
            })
            .detach();
            open_window(profile, state, private, preload_tabs, crashed, little, cx);
        });
    Ok(())
}

fn prepare_launch_state(
    mut state: BrowserState,
    initial_url: Option<String>,
    private: bool,
) -> BrowserState {
    if !state.settings.restore_session {
        state.tabs.clear();
        state.active_tab = None;
        state.closed.clear();
        state.split_groups.clear();
    }
    if let Some(url) = initial_url {
        let url = zen_state::normalize_url_or_search(&url, &state.settings.search_engine);
        if let Some(existing) = state
            .tabs
            .iter()
            .find(|tab| tab.url == url)
            .map(|tab| tab.id)
        {
            state.select_tab(existing);
        } else {
            state.new_tab(url, private);
        }
    }
    state
}

fn open_window(
    profile: Profile,
    state: BrowserState,
    private: bool,
    preload_tabs: bool,
    crashed: bool,
    little: bool,
    cx: &mut App,
) {
    let bounds = Bounds::centered(
        None,
        size(
            px(if little { 720.0 } else { 1280.0 }),
            px(if little { 560.0 } else { 820.0 }),
        ),
        cx,
    );
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: None,
            app_id: Some("dev.zenrust.browser".into()),
            window_background: WindowBackgroundAppearance::Opaque,
            window_decorations: Some(WindowDecorations::Client),
            window_min_size: Some(size(px(760.0), px(500.0))),
            inactive_frame_interval: None,
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                BrowserView::new(profile, state, private, preload_tabs, crashed, window, cx)
            })
        },
    );
    cx.spawn(async move |cx| {
        let window = opening.await.context("zen window failed to open")?;
        cx.update(|cx| cx.activate(true));
        let _ = window;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opening_url_retains_restored_tabs() {
        let mut state = BrowserState::default();
        state.new_tab("https://restored.test", false);
        let state = prepare_launch_state(state, Some("https://example.org".into()), false);
        assert_eq!(state.tabs.len(), 2);
        assert_eq!(state.active_tab().unwrap().url, "https://example.org/");
    }

    #[test]
    fn opening_existing_url_selects_existing_tab() {
        let mut state = BrowserState::default();
        state.new_tab("https://example.org/", false);
        let state = prepare_launch_state(state, Some("https://example.org".into()), false);
        assert_eq!(state.tabs.len(), 1);
        assert_eq!(state.active_tab().unwrap().url, "https://example.org/");
    }

    #[test]
    fn disabled_restore_clears_tab_runtime_state() {
        let mut state = BrowserState::default();
        let first = state.new_tab("https://one.test", false);
        let second = state.new_tab("https://two.test", false);
        state.split_tabs(vec![first, second], zen_state::SplitLayout::Horizontal);
        state.close_tab(first);
        state.settings.restore_session = false;
        let state = prepare_launch_state(state, None, false);
        assert!(state.tabs.is_empty());
        assert!(state.closed.is_empty());
        assert!(state.split_groups.is_empty());
        assert_eq!(state.active_tab, None);
    }
}
