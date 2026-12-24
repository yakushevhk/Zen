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
    let initial_url = args
        .iter()
        .skip(1)
        .find(|arg| !arg.starts_with('-'))
        .cloned();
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
            ]);
            cx.on_action(|_: &Quit, cx| cx.quit());
            cx.on_action(move |_: &NewWindow, cx| {
                let profile = if private {
                    Profile::private()
                } else {
                    Profile::open("default")
                };
                match profile {
                    Ok(profile) => open_window(profile, BrowserState::default(), private, cx),
                    Err(error) => log::error!("failed to open additional window: {error:#}"),
                }
            });
            cx.set_menus(vec![
                Menu {
                    name: "Zen".into(),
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
            open_window(profile, state, private, cx);
        });
    Ok(())
}

fn open_window(profile: Profile, state: BrowserState, private: bool, cx: &mut App) {
    let bounds = Bounds::centered(None, size(px(1280.0), px(820.0)), cx);
    let opening = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some(if private {
                    "Zen Private".into()
                } else {
                    "Zen".into()
                }),
                appears_transparent: true,
                ..Default::default()
            }),
            window_min_size: Some(size(px(760.0), px(500.0))),
            inactive_frame_interval: None,
            ..Default::default()
        },
        move |window, cx| cx.new(|cx| BrowserView::new(profile, state, private, window, cx)),
    );
    cx.spawn(async move |cx| {
        let window = opening.await.context("zen window failed to open")?;
        cx.update(|cx| cx.activate(true));
        let _ = window;
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}
