use std::time::Duration;

use anyhow::{Context as _, Result};
use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::{
    App, AppContext, Bounds, KeyBinding, Menu, MenuItem, TaskExt, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, actions, px, size,
};
use zen_profiles::Profile;
use zen_state::BrowserState;
use zen_ui::{BrowserView, bind_keys};

actions!(zen_app, [Quit, NewWindow]);

fn parse_context_arg(args: &[String]) -> Result<Option<String>> {
    let positions: Vec<usize> = args
        .iter()
        .enumerate()
        .filter_map(|(index, arg)| (arg == "--context").then_some(index))
        .collect();
    if positions.len() > 1 {
        anyhow::bail!("--context may only be supplied once");
    }
    let Some(index) = positions.first().copied() else {
        return Ok(None);
    };
    let Some(value) = args.get(index + 1) else {
        anyhow::bail!("--context requires a non-empty value");
    };
    if value.trim().is_empty() || value.starts_with('-') {
        anyhow::bail!("--context requires a non-empty value that is not another flag");
    }
    if value.len() > 32 {
        anyhow::bail!("--context is limited to 32 characters in this prototype");
    }
    if !value
        .chars()
        .all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_'))
    {
        anyhow::bail!(
            "--context supports only ASCII letters, digits, '-' and '_' in this prototype"
        );
    }
    Ok(Some(value.clone()))
}

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    if let Some(index) = args.iter().position(|arg| arg == "--content-process") {
        if let Some(token) = args.get(index + 1) {
            spawn_orphaned_content_watchdog();
            servo::run_content_process(token.clone());
        }
        return Ok(());
    }

    env_logger::Builder::from_env(env_logger::Env::default().default_filter_or("info")).init();
    let signal_quit = install_signal_quit_bridge();
    let private = args.iter().any(|arg| arg == "--private");
    let context = parse_context_arg(&args)?;
    if private && context.is_some() {
        anyhow::bail!(
            "--private cannot be combined with --context; private mode must stay ephemeral"
        );
    }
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
                && !args.get(index.saturating_sub(1)).is_some_and(|previous| {
                    previous == "--benchmark-tabs" || previous == "--context"
                })
        })
        .map(|(_, arg)| arg.clone())
        .next();
    let (profile, _profile_lock) = if private {
        (Profile::private()?, None)
    } else {
        let profile_name = context
            .as_deref()
            .map(|name| format!("context-{name}"))
            .unwrap_or_else(|| "default".into());
        let (profile, lock) = Profile::open_owned(&profile_name)?;
        (profile, Some(lock))
    };
    log::info!(
        "profile {} ownership: {}",
        profile.name,
        if profile.state_read_only {
            "secondary read-only"
        } else {
            "primary writer"
        }
    );
    let crashed = profile.mark_started().unwrap_or(false);
    let (state, startup_notice) = if !private {
        let (state, notice) = profile.load_session_recovering()?;
        (state.unwrap_or_default(), notice)
    } else {
        (BrowserState::default(), None)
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
            if let Some(receiver) = signal_quit {
                spawn_signal_quit_task(receiver, cx);
            }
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
            open_window(
                profile,
                state,
                private,
                preload_tabs,
                crashed,
                little,
                startup_notice,
                cx,
            );
        });
    Ok(())
}

#[cfg(target_os = "linux")]
fn force_exit_process(code: i32) -> ! {
    unsafe { libc::_exit(code) }
}

#[cfg(not(target_os = "linux"))]
fn force_exit_process(code: i32) -> ! {
    std::process::exit(code)
}

#[cfg(target_os = "linux")]
fn install_signal_quit_bridge() -> Option<UnboundedReceiver<i32>> {
    use std::io::{Error, ErrorKind};
    use std::os::unix::io::RawFd;

    let mut fds: [RawFd; 2] = [-1; 2];
    if unsafe { libc::pipe(fds.as_mut_ptr()) } != 0 {
        log::error!("signal quit pipe failed: {}", Error::last_os_error());
        return None;
    }
    let read_fd = fds[0];
    let write_fd = fds[1];
    unsafe {
        libc::fcntl(read_fd, libc::F_SETFD, libc::FD_CLOEXEC);
        libc::fcntl(write_fd, libc::F_SETFD, libc::FD_CLOEXEC);
        let flags = libc::fcntl(write_fd, libc::F_GETFL);
        libc::fcntl(write_fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
    }

    let mut registered = 0usize;
    for signal in [libc::SIGTERM, libc::SIGINT, libc::SIGHUP] {
        // The handler only performs the async-signal-safe write(2) operation.
        let registration = unsafe {
            signal_hook_registry::register(signal, move || {
                let byte = [signal as u8];
                libc::write(write_fd, byte.as_ptr().cast(), byte.len());
            })
        };
        match registration {
            Ok(_) => registered += 1,
            Err(error) => log::error!("signal {signal} registration failed: {error}"),
        }
    }
    if registered == 0 {
        unsafe {
            libc::close(read_fd);
            libc::close(write_fd);
        }
        return None;
    }

    let (sender, receiver) = unbounded();
    if let Err(error) = std::thread::Builder::new()
        .name("zen-signal-quit-bridge".into())
        .spawn(move || {
            loop {
                let mut byte = 0u8;
                let count = unsafe { libc::read(read_fd, (&mut byte as *mut u8).cast(), 1) };
                if count == 1 {
                    if sender.unbounded_send(byte as i32).is_err() {
                        break;
                    }
                } else if count == 0 {
                    break;
                } else {
                    let error = Error::last_os_error();
                    if error.kind() != ErrorKind::Interrupted {
                        break;
                    }
                }
            }
        })
    {
        log::error!("signal quit bridge thread failed: {error}");
        return None;
    }
    Some(receiver)
}

#[cfg(not(target_os = "linux"))]
fn install_signal_quit_bridge() -> Option<UnboundedReceiver<i32>> {
    None
}

fn spawn_signal_quit_task(mut receiver: UnboundedReceiver<i32>, cx: &mut App) {
    use futures::StreamExt as _;

    cx.spawn(async move |cx| {
        if let Some(signal) = receiver.next().await {
            log::info!("received signal {signal}; starting graceful browser shutdown");
            if let Err(error) = std::thread::Builder::new()
                .name("zen-signal-quit-timeout".into())
                .spawn(move || {
                    std::thread::sleep(Duration::from_secs(8));
                    log::error!(
                        "graceful shutdown after signal {signal} exceeded 8s; forcing process exit"
                    );
                    force_exit_process(128 + signal);
                })
            {
                log::error!("signal quit timeout thread failed: {error}");
            }
            cx.update(|cx| cx.quit());
        }
        anyhow::Ok(())
    })
    .detach_and_log_err(cx);
}

#[cfg(target_os = "linux")]
fn spawn_orphaned_content_watchdog() {
    let parent = std::env::var("ZEN_BROWSER_CONTENT_PARENT_PID")
        .ok()
        .and_then(|value| value.parse::<i32>().ok())
        .filter(|pid| *pid > 0)
        .unwrap_or_else(|| unsafe { libc::getppid() });
    let _ = std::thread::Builder::new()
        .name("zen-content-orphan-watchdog".into())
        .spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(100));
                if unsafe { libc::getppid() } != parent {
                    unsafe { libc::_exit(0) };
                }
            }
        });
}

#[cfg(not(target_os = "linux"))]
fn spawn_orphaned_content_watchdog() {}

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

#[allow(clippy::too_many_arguments)]
fn open_window(
    profile: Profile,
    state: BrowserState,
    private: bool,
    preload_tabs: bool,
    crashed: bool,
    little: bool,
    startup_notice: Option<String>,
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
            window_min_size: Some(size(px(320.0), px(240.0))),
            inactive_frame_interval: None,
            ..Default::default()
        },
        move |window, cx| {
            cx.new(|cx| {
                BrowserView::new(
                    profile,
                    state,
                    private,
                    preload_tabs,
                    crashed,
                    startup_notice,
                    window,
                    cx,
                )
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
    fn context_arg_requires_a_real_value() {
        let args = vec!["zen".into(), "--context".into()];
        assert!(parse_context_arg(&args).is_err());
        let args = vec!["zen".into(), "--context".into(), "--blank".into()];
        assert!(parse_context_arg(&args).is_err());
        let args = vec!["zen".into(), "--context".into(), "alpha".into()];
        assert_eq!(parse_context_arg(&args).unwrap().as_deref(), Some("alpha"));
        let args = vec![
            "zen".into(),
            "--context".into(),
            "alpha".into(),
            "--context".into(),
            "beta".into(),
        ];
        assert!(parse_context_arg(&args).is_err());
        let args = vec!["zen".into(), "--context".into(), "../alpha".into()];
        assert!(parse_context_arg(&args).is_err());
        let args = vec!["zen".into(), "--context".into(), "a".repeat(33)];
        assert!(parse_context_arg(&args).is_err());
    }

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
