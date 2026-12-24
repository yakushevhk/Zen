use anyhow::{Context as _, Result};
use gpui::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, TaskExt, TitlebarOptions, WindowBounds,
    WindowOptions, actions, px, size,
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
    let profile = if private {
        Profile::private()?
    } else {
        Profile::open("default")?
    };
    let crashed = profile.mark_started().unwrap_or(false);
    let mut state = if !private {
        profile.load_session()?.unwrap_or_default()
    } else {
        BrowserState::default()
    };
    let _previous_crash = crashed;
    if !state.settings.restore_session {
        state.tabs.clear();
        state.active_tab = None;
    }
    if let Some(url) = initial_url {
        state.tabs.clear();
        state.active_tab = None;
        state.new_tab(
            zen_state::normalize_url_or_search(&url, &state.settings.search_engine),
            private,
        );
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
            bind_keys(cx);
            cx.bind_keys([
                KeyBinding::new("ctrl-q", Quit, None),
                KeyBinding::new("ctrl-shift-w", NewWindow, None),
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
            open_window(profile, state, private, preload_tabs, cx);
        });
    Ok(())
}

fn open_window(
    profile: Profile,
    state: BrowserState,
    private: bool,
    preload_tabs: bool,
    cx: &mut App,
) {
    let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(if private {
                    "Zen Rust Private (experimental)".into()
                } else {
                    "Zen Rust (experimental)".into()
                }),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(760.0), px(500.0))),
            inactive_frame_interval: None,
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| BrowserView::new(profile, state, private, preload_tabs, window, cx))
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
