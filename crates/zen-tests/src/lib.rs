//! Engine integration test helpers.

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::channel;
    use std::thread;
    use std::time::{Duration, Instant};

    use dpi::PhysicalSize;
    use futures::channel::mpsc::unbounded;
    use zen_engine::servo::{
        InputEvent, JSValue, MouseButton, MouseButtonAction, MouseButtonEvent, WebViewPoint,
    };
    use zen_engine::{EngineConfig, EngineEvent, EngineRuntime};
    use zen_state::TabId;

    fn fixture_server() -> String {
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind fixture server");
        let address = listener.local_addr().expect("fixture server address");
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let mut request = [0_u8; 8192];
                let _ = stream.read(&mut request);
                let request = String::from_utf8_lossy(&request);
                let path = request
                    .lines()
                    .next()
                    .and_then(|line| line.split_whitespace().nth(1))
                    .unwrap_or("/")
                    .split('?')
                    .next()
                    .unwrap_or("/");
                if path == "/slow.html" {
                    thread::sleep(Duration::from_millis(1200));
                    let body = "<!doctype html><title>slow fixture</title>slow fixture loaded";
                    let response = format!(
                        "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    let _ = stream.write_all(response.as_bytes());
                    continue;
                }
                let (content_type, body) = match path {
                    "/resources/testharness.js" => (
                        "text/javascript",
                        include_str!("../fixtures/wpt/resources/testharness.js").to_string(),
                    ),
                    "/resources/testharnessreport.js" => (
                        "text/javascript",
                        include_str!("../fixtures/wpt/resources/testharnessreport.js").to_string(),
                    ),
                    "/common.js" => (
                        "text/javascript",
                        include_str!("../fixtures/wpt/dom/nodes/common.js").to_string(),
                    ),
                    "/wpt/Node-isEqualNode.html" => (
                        "text/html; charset=utf-8",
                        wpt_page(include_str!(
                            "../fixtures/wpt/dom/nodes/Node-isEqualNode.html"
                        )),
                    ),
                    "/wpt/Node-contains.html" => (
                        "text/html; charset=utf-8",
                        wpt_page(include_str!("../fixtures/wpt/dom/nodes/Node-contains.html")),
                    ),
                    "/wpt/Element-children.html" => (
                        "text/html; charset=utf-8",
                        wpt_page(include_str!(
                            "../fixtures/wpt/dom/nodes/Element-children.html"
                        )),
                    ),
                    "/find.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>find fixture</title><h1>alpha match here</h1><div style='height:3000px'>tall spacer</div><p>beta match middle</p><p>gamma match tail</p>".into(),
                    ),
                    "/unload.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>unload fixture</title><script>window.addEventListener('beforeunload', function (e) { e.preventDefault(); e.returnValue = ''; });</script><a href='/second.html'>away</a>unload".into(),
                    ),
                    "/theme-probe.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>theme probe</title><div id=p>pending</div><script>document.getElementById('p').textContent='prefers-dark:'+window.matchMedia('(prefers-color-scheme: dark)').matches</script>".into(),
                    ),
                    "/second.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>second fixture</title>second".into(),
                    ),
                    "/suspension.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>suspension fixture</title><input id=name value=typed><select><option>First<option>Second</select><video id=media controls loop></video><div style='height:1600px'>tail</div>".into(),
                    ),
                    "/animation.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>animation fixture</title><style>body{background:white}#box{width:40px;height:40px;background:red;animation:move 1s linear infinite alternate}@keyframes move{from{transform:translateX(0);background:red}to{transform:translateX(120px);background:blue}}</style><div id=box></div><script>window.framesRun=0;function frame(){window.framesRun++;document.title='frame '+window.framesRun;requestAnimationFrame(frame)};requestAnimationFrame(frame)</script>".into(),
                    ),
                    "/favicon-data.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>data favicon</title><link rel=icon href='data:image/png;base64,iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg=='>data".into(),
                    ),
                    "/favicon-svg.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>svg favicon</title><link rel=icon type='image/svg+xml' href='/favicon.svg'>svg".into(),
                    ),
                    "/favicon-svg-no-type.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>svg favicon</title><link rel=icon sizes=any href='/favicon.svg'>svg".into(),
                    ),
                    "/favicon-missing.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>missing favicon</title><link rel=icon href='/missing.ico'>missing".into(),
                    ),
                    "/favicon.svg" => (
                        "image/svg+xml",
                        "<svg xmlns='http://www.w3.org/2000/svg' width='16' height='16'><rect width='16' height='16' fill='#3366aa'/></svg>".into(),
                    ),
                    "/storage-write.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>storage write</title><script>localStorage.setItem('zen-persist','yes')</script>write".into(),
                    ),
                    "/storage-read.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>storage read</title>read".into(),
                    ),
                    "/unstyled-probe.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>unstyled probe</title><h1>unstyled probe</h1>".into(),
                    ),
                    "/explicit-white.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>explicit white</title><style>body { background: white; }</style><h1>explicit white</h1>".into(),
                    ),
                    "/file-link.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>file link fixture</title><a href='file:///etc/passwd'>read local file</a>filelink".into(),
                    ),
                    "/ws-probe.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>ws probe</title><script>var q=new URLSearchParams(location.search);var port=q.get('port');var host=q.get('host');window.wsprobe={loop:'pending',remote:'pending'};try{var a=new WebSocket('ws://127.0.0.1:'+port+'/');a.onopen=function(){window.wsprobe.loop='open'};a.onerror=function(){window.wsprobe.loop='error'}}catch(e){window.wsprobe.loop='throw'}try{var b=new WebSocket('ws://'+host+':'+port+'/');b.onopen=function(){window.wsprobe.remote='open'};b.onerror=function(){window.wsprobe.remote='error'}}catch(e){window.wsprobe.remote='throw'}</script>wsprobe".into(),
                    ),
                    "/external-probe.html" => (
                        "text/html; charset=utf-8",
                        "<!doctype html><title>external probe</title><script>window.probe={img:'pending',fetch:'pending',ws:'pending'};var i=new Image();i.onload=function(){window.probe.img='loaded'};i.onerror=function(){window.probe.img='error'};i.src='http://example.com/pixel.png';fetch('http://example.com/').then(function(){window.probe.fetch='ok'}).catch(function(){window.probe.fetch='error'});try{var w=new WebSocket('ws://example.com/');w.onopen=function(){window.probe.ws='open'};w.onerror=function(){window.probe.ws='error'}}catch(e){window.probe.ws='throw'}</script>probe".into(),
                    ),
                    _ => (
                        "text/html; charset=utf-8",
                        include_str!("../fixtures/basic.html").to_string(),
                    ),
                };
                let cookie = if path == "/set-cookie" || path == "/storage-write.html" {
                    "Set-Cookie: isolation_server=1; Max-Age=3600; SameSite=Lax\r\n"
                } else {
                    ""
                };
                if path == "/redirect-external" {
                    let response = "HTTP/1.1 302 Found\r\nlocation: http://example.com/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n";
                    let _ = stream.write_all(response.as_bytes());
                    continue;
                }
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\n{cookie}connection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}/")
    }

    fn wpt_page(source: &str) -> String {
        const INSTRUMENTATION: &str = "<script>window.wptResults={tests:[],done:false,status:null};add_result_callback(function(test){window.wptResults.tests.push({name:String(test.name),status:String(test.status),message:test.message?String(test.message):null})});add_completion_callback(function(tests,status){window.wptResults.done=true;window.wptResults.status=String(status&&status.status)});</script>";
        source
            .replace(
                "<script src=\"/resources/testharnessreport.js\"></script>",
                &format!(
                    "<script src=\"/resources/testharnessreport.js\"></script>{INSTRUMENTATION}"
                ),
            )
            .replace(
                "<script src=/resources/testharnessreport.js></script>",
                &format!("<script src=/resources/testharnessreport.js></script>{INSTRUMENTATION}"),
            )
    }

    fn engine(root: std::path::PathBuf, temporary_storage: bool) -> EngineRuntime {
        engine_with_reset(root, temporary_storage, true)
    }

    fn engine_with_reset(
        root: std::path::PathBuf,
        temporary_storage: bool,
        reset: bool,
    ) -> EngineRuntime {
        if reset {
            let _ = std::fs::remove_dir_all(&root);
        }
        std::fs::create_dir_all(&root).expect("create test profile");
        let (sender, _receiver) = unbounded();
        let config = EngineConfig {
            config_dir: root,
            temporary_storage,
            multiprocess: false,
            sandbox: false,
            ..EngineConfig::default()
        };
        EngineRuntime::new(config, sender).expect("create Servo runtime")
    }

    fn wait_for_complete(engine: &mut EngineRuntime, tab: TabId) {
        let shared = engine.shared();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut complete = false;
        while Instant::now() < deadline && !complete {
            engine.spin();
            for event in shared.drain_events() {
                match event {
                    EngineEvent::LoadChanged {
                        tab: event_tab,
                        status,
                    } if event_tab == tab => {
                        complete |= matches!(status, zen_engine::EngineLoadStatus::Complete)
                    }
                    EngineEvent::Crashed { reason, .. } => panic!("engine crashed: {reason}"),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(complete, "page did not reach LoadStatus::Complete");
    }

    fn evaluate(engine: &mut EngineRuntime, tab: TabId, script: &str) -> JSValue {
        let (sender, receiver) = channel();
        assert!(engine.evaluate(tab, script.to_string(), move |result| {
            let _ = sender.send(result);
        }));
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            engine.spin();
            if let Ok(result) = receiver.try_recv() {
                return result.expect("JavaScript evaluation failed");
            }
            assert!(Instant::now() < deadline, "timed out evaluating {script}");
            thread::sleep(Duration::from_millis(10));
        }
    }

    /// Like `evaluate` but returns None instead of panicking when evaluation
    /// fails — needed before the document/script environment exists.
    fn try_evaluate(engine: &mut EngineRuntime, tab: TabId, script: &str) -> Option<JSValue> {
        let (sender, receiver) = channel();
        if !engine.evaluate(tab, script.to_string(), move |result| {
            let _ = sender.send(result);
        }) {
            return None;
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            engine.spin();
            if let Ok(result) = receiver.try_recv() {
                return result.ok();
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(10));
        }
    }

    fn walkdir_files(root: &std::path::Path) -> usize {
        let mut count = 0;
        let mut pending = vec![root.to_path_buf()];
        while let Some(path) = pending.pop() {
            let Ok(entries) = std::fs::read_dir(path) else {
                continue;
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    pending.push(path);
                } else {
                    count += 1;
                }
            }
        }
        count
    }

    fn spin_until(
        engine: &mut EngineRuntime,
        mut condition: impl FnMut(&mut EngineRuntime) -> bool,
    ) {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            engine.spin();
            if condition(engine) {
                return;
            }
            thread::sleep(Duration::from_millis(10));
        }
        panic!("condition timed out");
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_engine_loads_js_css_input_resize_and_multiple_tabs() {
        let url = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-engine-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        wait_for_complete(&mut engine, tab);

        let title = evaluate(&mut engine, tab, "document.title");
        assert!(matches!(title, JSValue::String(title) if title == "Servo integration OK"));
        let js = evaluate(&mut engine, tab, "document.body.dataset.js");
        assert!(matches!(js, JSValue::String(value) if value == "executed"));
        let storage = evaluate(&mut engine, tab, "localStorage.getItem('zen-fixture')");
        assert!(matches!(storage, JSValue::String(value) if value == "stored"));
        let cookie = evaluate(
            &mut engine,
            tab,
            "document.cookie.includes('zen_fixture=1')",
        );
        assert!(matches!(cookie, JSValue::Boolean(true)));

        let rect = evaluate(
            &mut engine,
            tab,
            "JSON.stringify(document.getElementById('early').getBoundingClientRect())",
        );
        let JSValue::String(rect) = rect else {
            panic!("input rectangle was not serialized: {rect:?}")
        };
        let rect: serde_json::Value = serde_json::from_str(&rect).expect("parse input rectangle");
        let x = rect["x"].as_f64().unwrap() + rect["width"].as_f64().unwrap() / 2.0;
        let y = rect["y"].as_f64().unwrap() + rect["height"].as_f64().unwrap() / 2.0;
        let point = WebViewPoint::Page(euclid::Point2D::new(x as f32, y as f32));
        for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
            assert!(engine.input(
                tab,
                InputEvent::MouseButton(MouseButtonEvent::new(action, MouseButton::Primary, point))
            ));
        }
        spin_until(
            &mut engine,
            |engine| matches!(evaluate(engine, tab, "document.activeElement.id"), JSValue::String(id) if id == "early"),
        );

        engine.resize(tab, PhysicalSize::new(640, 480));
        let shared = engine.shared();
        spin_until(&mut engine, |_| {
            shared
                .frame(tab)
                .is_some_and(|frame| frame.width() == 640 && frame.height() == 480)
        });

        let second = TabId::new();
        engine
            .create_tab(second, &url, PhysicalSize::new(320, 240), 1.0)
            .expect("create second engine tab");
        wait_for_complete(&mut engine, second);
        assert_eq!(engine.tab_count(), 2);
        assert!(engine.close_tab(second));
        assert_eq!(engine.tab_count(), 1);

        let frame = shared
            .frame(tab)
            .expect("no compositor frame was read back");
        assert!(
            frame.pixels().any(|pixel| pixel.0[..3] != [0, 0, 0]),
            "frame is entirely black"
        );
        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_container_field_does_not_isolate_storage_repro() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-container-repro-{}", std::process::id()));
        let mut engine = engine(root.clone(), false);
        let writer = TabId::new();
        engine
            .create_tab(
                writer,
                &format!("{base}storage-write.html"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .expect("create writer tab");
        wait_for_complete(&mut engine, writer);
        for _ in 0..80 {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }

        let reader = TabId::new();
        engine
            .create_tab(
                reader,
                &format!("{base}storage-read.html"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .expect("create reader tab");
        wait_for_complete(&mut engine, reader);

        // Reproduces the per-tab container boundary: EngineRuntime::create_tab has
        // no container/user-context parameter, so two same-origin tabs share the
        // engine's public cookie jar and localStorage even if browser chrome
        // places them in workspaces with different cosmetic container labels.
        let cookie = evaluate(
            &mut engine,
            reader,
            "document.cookie.includes('isolation_server=1')",
        );
        let local = evaluate(
            &mut engine,
            reader,
            "localStorage.getItem('zen-persist') === 'yes'",
        );
        assert!(matches!(cookie, JSValue::Boolean(true)));
        assert!(matches!(local, JSValue::Boolean(true)));
        engine.close_tab(reader);
        engine.close_tab(writer);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_stop_cancels_pending_delayed_navigation_repro() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-stop-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), false);
        let tab = TabId::new();
        engine
            .create_tab(
                tab,
                &format!("{base}second.html"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .expect("create initial tab");
        wait_for_complete(&mut engine, tab);

        engine
            .navigate(tab, &format!("{base}slow.html"))
            .expect("start delayed navigation");
        for _ in 0..20 {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }
        assert!(engine.stop(tab));

        // Stay on the already active document past the point where the delayed
        // response would otherwise arrive and replace it.
        let deadline = Instant::now() + Duration::from_millis(1800);
        while Instant::now() < deadline {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }
        let text = evaluate(
            &mut engine,
            tab,
            "document.body ? document.body.textContent : ''",
        );
        assert!(
            matches!(text, JSValue::String(ref value) if value.contains("second") && !value.contains("slow fixture loaded")),
            "stop did not preserve the active document: {text:?}"
        );
        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_private_storage_is_isolated_from_persistent_profile() {
        let url = fixture_server();
        let suffix = std::process::id();
        let persistent_root = std::env::temp_dir().join(format!("zen-normal-test-{suffix}"));
        let private_root = std::env::temp_dir().join(format!("zen-private-test-{suffix}"));
        let exe = std::env::current_exe().expect("test executable");
        for (mode, root, expected) in [
            ("store-private", &private_root, "true"),
            ("read-private", &private_root, "false"),
        ] {
            let output = std::process::Command::new(&exe)
                .arg("tests::private_storage_actor")
                .args(["--ignored", "--exact", "--nocapture"])
                .env("ZEN_TEST_MODE", mode)
                .env("ZEN_TEST_URL", &url)
                .env("ZEN_TEST_ROOT", root)
                .output()
                .expect("spawn private storage actor");
            assert!(
                output.status.success(),
                "{mode} failed\nstdout:{}\nstderr:{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let stdout = String::from_utf8_lossy(&output.stdout);
            assert!(
                stdout.contains(&format!("storage-result={expected}")),
                "{mode} returned unexpected storage: {stdout}"
            );
            assert!(
                stdout.contains("storage-files=0"),
                "{mode} wrote private storage files: {stdout}"
            );
        }
        let _ = std::fs::remove_dir_all(persistent_root);
        let _ = std::fs::remove_dir_all(private_root);
    }

    #[test]
    #[ignore = "helper actor for private isolation; run through the parent integration test"]
    fn private_storage_actor() {
        let Ok(mode) = std::env::var("ZEN_TEST_MODE") else {
            return;
        };
        let url = std::env::var("ZEN_TEST_URL").expect("actor url");
        let root = std::path::PathBuf::from(std::env::var("ZEN_TEST_ROOT").expect("actor root"));
        let private = mode.ends_with("private");
        let mut engine = engine(root.clone(), private);
        let tab = TabId::new();
        let path = if mode.starts_with("store") {
            // Writes both a cookie (Set-Cookie header) and localStorage so the
            // read pass proves neither cross the private boundary.
            "storage-write.html"
        } else {
            "read-cookie"
        };
        engine
            .create_tab(
                tab,
                &format!("{url}{path}"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .unwrap();
        wait_for_complete(&mut engine, tab);
        for _ in 0..150 {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }
        let value = evaluate(
            &mut engine,
            tab,
            "document.cookie.includes('isolation_server=1') || localStorage.getItem('zen-persist') === 'yes'",
        );
        let rendered = match value {
            JSValue::Boolean(value) => value.to_string(),
            other => panic!("unexpected storage value {other:?}"),
        };
        println!("storage-result={rendered}");
        engine.close_tab(tab);
        let files = walkdir_files(&root);
        println!("storage-files={files}");
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_favicon_data_svg_and_missing_fallback_behavior() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-favicon-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        for page in [
            "favicon-data.html",
            "favicon-svg.html",
            "favicon-svg-no-type.html",
            "favicon-missing.html",
        ] {
            let tab = TabId::new();
            engine
                .create_tab(
                    tab,
                    &format!("{base}{page}"),
                    PhysicalSize::new(320, 240),
                    1.0,
                )
                .unwrap();
            let shared = engine.shared();
            let deadline = Instant::now() + Duration::from_secs(12);
            let mut complete = false;
            let mut favicons = 0;
            let mut favicon_sizes = Vec::new();
            while Instant::now() < deadline && (!complete || favicons == 0) {
                engine.spin();
                for event in shared.drain_events() {
                    match event {
                        EngineEvent::LoadChanged {
                            tab: event_tab,
                            status,
                        } if event_tab == tab => {
                            complete |= matches!(status, zen_engine::EngineLoadStatus::Complete)
                        }
                        EngineEvent::FaviconChanged {
                            tab: event_tab,
                            width,
                            height,
                            rgba,
                        } if event_tab == tab => {
                            favicons += 1;
                            favicon_sizes.push((width, height, rgba.len()));
                        }
                        EngineEvent::Crashed { reason, .. } => panic!("engine crashed: {reason}"),
                        _ => {}
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            println!("{page}: complete={complete} favicons={favicons} sizes={favicon_sizes:?}");
            assert!(complete, "{page} did not complete");
            let expected_favicons = usize::from(page != "favicon-missing.html");
            assert_eq!(
                favicons, expected_favicons,
                "unexpected favicon capability for {page}"
            );
            for (width, height, len) in favicon_sizes {
                assert_eq!(len, width as usize * height as usize * 4);
                assert!(width <= 512 && height <= 512);
            }
            engine.close_tab(tab);
        }
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a fresh Servo runtime; run one test per process with --ignored"]
    fn suspension_safety_script_detects_clean_dirty_form_and_media_position() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-suspension-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(
                tab,
                &format!("{base}suspension.html"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .unwrap();
        wait_for_complete(&mut engine, tab);

        let report = evaluate(&mut engine, tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(matches!(&report, JSValue::String(report) if report.starts_with("safe|")));

        evaluate(
            &mut engine,
            tab,
            "document.getElementById('name').value='typed-user-edit'",
        );
        let report = evaluate(&mut engine, tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(matches!(&report, JSValue::String(report) if report.starts_with("blocked|")));

        evaluate(
            &mut engine,
            tab,
            "document.getElementById('name').value='typed'",
        );
        let report = evaluate(&mut engine, tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(matches!(&report, JSValue::String(report) if report.starts_with("safe|")));

        evaluate(
            &mut engine,
            tab,
            "Object.defineProperty(document.getElementById('media'), 'currentTime', {value: 1, configurable: true}); undefined",
        );
        let report = evaluate(&mut engine, tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(matches!(&report, JSValue::String(report) if report.starts_with("blocked|")));
        engine.close_tab(tab);

        let iframe_tab = TabId::new();
        engine
            .create_tab(
                iframe_tab,
                &format!("{base}suspension.html"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .unwrap();
        wait_for_complete(&mut engine, iframe_tab);
        evaluate(
            &mut engine,
            iframe_tab,
            "const frame=document.createElement('iframe'); frame.id='child'; frame.srcdoc='<input value=typed>'; document.body.appendChild(frame); undefined",
        );
        spin_until(&mut engine, |engine| {
            matches!(
                evaluate(
                    engine,
                    iframe_tab,
                    "!!document.getElementById('child').contentDocument"
                ),
                JSValue::Boolean(true)
            )
        });
        let report = evaluate(&mut engine, iframe_tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(
            matches!(&report, JSValue::String(report) if report.starts_with("safe|")),
            "same-origin clean iframe should be safe: {report:?}"
        );
        evaluate(
            &mut engine,
            iframe_tab,
            "document.getElementById('child').contentDocument.querySelector('input').value='edited'; undefined",
        );
        let report = evaluate(&mut engine, iframe_tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(
            matches!(&report, JSValue::String(report) if report.starts_with("blocked|")),
            "dirty same-origin iframe should block: {report:?}"
        );
        engine.close_tab(iframe_tab);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a fresh Servo runtime; run one test per process with --ignored"]
    fn servo_user_script_dirty_tracker_marks_input_events() {
        let base = fixture_server();
        let root =
            std::env::temp_dir().join(format!("zen-dirty-tracker-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(
                tab,
                &format!("{base}suspension.html"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .unwrap();
        wait_for_complete(&mut engine, tab);

        let installed = evaluate(
            &mut engine,
            tab,
            "window.__zenDirtyTrackerInstalled === true && window.__zenMutationEvents === 0",
        );
        assert!(
            matches!(installed, JSValue::Boolean(true)),
            "document-start tracker should be installed with zero events: {installed:?}"
        );
        let report = evaluate(&mut engine, tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(matches!(&report, JSValue::String(report) if report.starts_with("safe|")));

        evaluate(
            &mut engine,
            tab,
            "const el=document.getElementById('name'); el.value=el.defaultValue; el.dispatchEvent(new Event('input',{bubbles:true})); undefined",
        );
        let counted = evaluate(&mut engine, tab, "window.__zenMutationEvents > 0");
        assert!(
            matches!(counted, JSValue::Boolean(true)),
            "input event should increment the document-start tracker: {counted:?}"
        );
        let report = evaluate(&mut engine, tab, zen_ui::SUSPENSION_SAFETY_SCRIPT);
        assert!(
            matches!(&report, JSValue::String(report) if report.starts_with("blocked|")),
            "mutation events must block suspension even when snapshot values are pristine: {report:?}"
        );
        engine.close_tab(tab);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a fresh Servo runtime; run one test per process with --ignored"]
    fn servo_hidden_webview_still_evaluates_javascript() {
        let base = fixture_server();
        let root =
            std::env::temp_dir().join(format!("zen-hidden-eval-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(
                tab,
                &format!("{base}browser-test.html"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .unwrap();
        wait_for_complete(&mut engine, tab);
        engine.set_visible(tab, false);
        let value = evaluate(&mut engine, tab, "'hidden-eval-ok'");
        assert!(matches!(value, JSValue::String(value) if value == "hidden-eval-ok"));
        engine.close_tab(tab);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a fresh Servo runtime; run one test per process with --ignored"]
    fn servo_animation_frames_progress_on_refresh_driver() {
        let url = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-test-anim-{}", std::process::id()));
        let mut engine = engine(root, true);
        let tab = TabId::new();
        engine
            .create_tab(
                tab,
                &format!("{url}animation.html"),
                PhysicalSize::new(320, 200),
                1.0,
            )
            .expect("create animation tab");
        wait_for_complete(&mut engine, tab);
        let first = evaluate(&mut engine, tab, "window.framesRun");
        let deadline = Instant::now() + Duration::from_millis(1500);
        while Instant::now() < deadline {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }
        let second = evaluate(&mut engine, tab, "window.framesRun");
        println!("animation-frames first={first:?} second={second:?}");
        let JSValue::Number(first) = first else {
            panic!("unexpected first frame value: {first:?}");
        };
        let JSValue::Number(second) = second else {
            panic!("unexpected second frame value: {second:?}");
        };
        assert!(
            second >= first + 5.0,
            "animation frames did not progress: {first} -> {second}"
        );
        engine.close_tab(tab);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_500_open_close_soak_has_deterministic_cleanup() {
        let root = std::env::temp_dir().join(format!("zen-soak-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        for _ in 0..10 {
            let tab = TabId::new();
            engine
                .create_tab(tab, "about:blank", PhysicalSize::new(32, 24), 1.0)
                .expect("create warmup tab");
            engine.spin();
            assert!(engine.close_tab(tab));
            engine.spin();
        }
        let initial_stats = engine.memory_stats();
        let initial_fds = std::fs::read_dir("/proc/self/fd")
            .map(|entries| entries.count())
            .unwrap_or(0);
        let started = Instant::now();
        for iteration in 0..500 {
            let tab = TabId::new();
            engine
                .create_tab(tab, "about:blank", PhysicalSize::new(32, 24), 1.0)
                .expect("create soak tab");
            engine.spin();
            assert!(engine.close_tab(tab), "close missing tab at {iteration}");
            engine.spin();
            if (iteration + 1) % 100 == 0 {
                let stats = engine.memory_stats();
                assert_eq!(stats.tabs, 0, "tabs leaked at {}", iteration + 1);
                assert_eq!(stats.frames, 0, "frames leaked at {}", iteration + 1);
                assert_eq!(stats.dirty_frames, 0, "dirty frames leaked");
                assert_eq!(stats.frame_timestamp_entries, 0, "frame timestamps leaked");
                assert_eq!(stats.permission_requests, 0, "permission requests leaked");
                assert_eq!(stats.embedder_controls, 0, "embedder controls leaked");
                assert_eq!(stats.backends, 0, "render backends leaked");
            }
        }
        let final_stats = engine.memory_stats();
        let final_fds = std::fs::read_dir("/proc/self/fd")
            .map(|entries| entries.count())
            .unwrap_or(0);
        let rss_kib = std::fs::read_to_string("/proc/self/status")
            .ok()
            .and_then(|status| {
                status
                    .lines()
                    .find(|line| line.starts_with("VmRSS:"))
                    .and_then(|line| line.split_whitespace().nth(1))
                    .and_then(|value| value.parse::<usize>().ok())
            })
            .unwrap_or(0);
        println!("soak-ms={}", started.elapsed().as_millis());
        println!("soak-fds={initial_fds}->{final_fds}");
        println!("soak-rss-kib={rss_kib}");
        println!("soak-stats={initial_stats:?}->{final_stats:?}");
        assert_eq!(final_stats, initial_stats);
        let fd_targets = std::fs::read_dir("/proc/self/fd")
            .map(|entries| {
                entries
                    .filter_map(Result::ok)
                    .filter_map(|entry| {
                        std::fs::read_link(entry.path())
                            .ok()
                            .map(|target| target.display().to_string())
                    })
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        println!("soak-fd-targets={fd_targets:?}");
        assert!(
            final_fds <= initial_fds + 1,
            "fd count grew {initial_fds}->{final_fds}"
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_persistent_storage_survives_restarts_and_clears() {
        let url = fixture_server();
        let url_other = fixture_server();
        let suffix = std::process::id();
        let root = std::env::temp_dir().join(format!("zen-persist-a-{suffix}"));
        let other_profile = std::env::temp_dir().join(format!("zen-persist-b-{suffix}"));
        let exe = std::env::current_exe().expect("test executable");
        let run_actor = |mode: &str, root: &std::path::Path, url: &str| {
            let output = std::process::Command::new(&exe)
                .arg("tests::persistent_storage_actor")
                .args(["--ignored", "--exact", "--nocapture"])
                .env("ZEN_TEST_MODE", mode)
                .env("ZEN_TEST_URL", url)
                .env("ZEN_TEST_ROOT", root)
                .output()
                .expect("spawn persistent storage actor");
            assert!(
                output.status.success(),
                "{mode} failed\nstdout:{}\nstderr:{}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            String::from_utf8_lossy(&output.stdout).into_owned()
        };

        let written = run_actor("write-persistent", &root, &url);
        assert!(written.contains("write-local=true"), "{written}");
        assert!(written.contains("write-cookie=true"), "{written}");
        assert!(written.contains("clientstorage-dir=true"), "{written}");
        for restart in 1..=3 {
            let read = run_actor("read-persistent", &root, &url);
            assert!(
                read.contains("read-local=true") && read.contains("read-cookie=true"),
                "restart {restart} lost storage: {read}"
            );
        }

        let isolated_profile = run_actor("read-persistent", &other_profile, &url);
        assert!(
            isolated_profile.contains("read-local=false")
                && isolated_profile.contains("read-cookie=false"),
            "separate profile saw storage: {isolated_profile}"
        );
        let isolated_origin = run_actor("read-persistent", &root, &url_other);
        assert!(
            isolated_origin.contains("read-local=false"),
            "different origin saw localStorage: {isolated_origin}"
        );

        let cleared = run_actor("clear-persistent", &root, &url);
        assert!(
            cleared.contains("after-clear-local=false")
                && cleared.contains("after-clear-cookie=false"),
            "clear did not remove live storage: {cleared}"
        );
        let after_clear = run_actor("read-persistent", &root, &url);
        assert!(
            after_clear.contains("read-local=false") && after_clear.contains("read-cookie=false"),
            "clear did not survive restart: {after_clear}"
        );
        let _ = std::fs::remove_dir_all(root);
        let _ = std::fs::remove_dir_all(other_profile);
    }

    #[test]
    #[ignore = "helper actor for persistent storage; run through the parent integration test"]
    fn persistent_storage_actor() {
        let Ok(mode) = std::env::var("ZEN_TEST_MODE") else {
            return;
        };
        let url = std::env::var("ZEN_TEST_URL").expect("actor url");
        let root = std::path::PathBuf::from(std::env::var("ZEN_TEST_ROOT").expect("actor root"));
        let reset = mode == "write-persistent";
        let mut engine = engine_with_reset(root.clone(), false, reset);
        let tab = TabId::new();
        let page = if mode == "write-persistent" {
            "storage-write.html"
        } else {
            "storage-read.html"
        };
        engine
            .create_tab(
                tab,
                &format!("{url}{page}"),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .unwrap();
        wait_for_complete(&mut engine, tab);
        for _ in 0..150 {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }
        let local = matches!(
            evaluate(
                &mut engine,
                tab,
                "localStorage.getItem('zen-persist') === 'yes'"
            ),
            JSValue::Boolean(true)
        );
        let cookie = matches!(
            evaluate(
                &mut engine,
                tab,
                "document.cookie.includes('isolation_server=1')"
            ),
            JSValue::Boolean(true)
        );
        match mode.as_str() {
            "write-persistent" => {
                println!("write-local={local}");
                println!("write-cookie={cookie}");
            }
            "read-persistent" => {
                println!("read-local={local}");
                println!("read-cookie={cookie}");
            }
            "clear-persistent" => {
                println!("before-clear-local={local}");
                println!("before-clear-cookie={cookie}");
                engine.clear_site_data();
                for _ in 0..200 {
                    engine.spin();
                    thread::sleep(Duration::from_millis(10));
                }
                let local = matches!(
                    evaluate(
                        &mut engine,
                        tab,
                        "localStorage.getItem('zen-persist') === 'yes'"
                    ),
                    JSValue::Boolean(true)
                );
                let cookie = matches!(
                    evaluate(
                        &mut engine,
                        tab,
                        "document.cookie.includes('isolation_server=1')"
                    ),
                    JSValue::Boolean(true)
                );
                println!("after-clear-local={local}");
                println!("after-clear-cookie={cookie}");
            }
            _ => {}
        }
        engine.close_tab(tab);
        if mode == "write-persistent" {
            println!(
                "clientstorage-dir={}",
                root.join("clientstorage/default_v1").exists()
            );
        }
        drop(engine);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_public_wpt_dom_subset() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-wpt-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        for test in [
            "Node-isEqualNode.html",
            "Node-contains.html",
            "Element-children.html",
        ] {
            let tab = TabId::new();
            let url = format!("{base}wpt/{test}");
            engine
                .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
                .unwrap();
            wait_for_complete(&mut engine, tab);
            spin_until(&mut engine, |engine| {
                matches!(
                    evaluate(engine, tab, "window.wptResults && window.wptResults.done"),
                    JSValue::Boolean(true)
                )
            });
            let count = evaluate(&mut engine, tab, "window.wptResults.tests.length");
            let failures = evaluate(
                &mut engine,
                tab,
                "window.wptResults.tests.filter(test=>test.status!=='0').length",
            );
            assert!(
                matches!(count, JSValue::Number(count) if count > 0.0),
                "{test} ran no tests"
            );
            assert!(
                matches!(failures, JSValue::Number(failures) if failures == 0.0),
                "{test} had WPT failures"
            );
            engine.close_tab(tab);
        }
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    fn click_link(engine: &mut EngineRuntime, tab: TabId) {
        let rect = evaluate(
            engine,
            tab,
            "JSON.stringify(document.querySelector('a').getBoundingClientRect())",
        );
        let JSValue::String(rect) = rect else {
            panic!("link rect evaluation failed: {rect:?}");
        };
        let rect: serde_json::Value = serde_json::from_str(&rect).expect("parse link rect");
        let x = rect["x"].as_f64().unwrap() + rect["width"].as_f64().unwrap() / 2.0;
        let y = rect["y"].as_f64().unwrap() + rect["height"].as_f64().unwrap() / 2.0;
        let point = WebViewPoint::Page(euclid::Point2D::new(x as f32, y as f32));
        for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
            assert!(engine.input(
                tab,
                InputEvent::MouseButton(MouseButtonEvent::new(action, MouseButton::Primary, point))
            ));
        }
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_protocol_boundary_denies_content_data_and_privileged_schemes() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-protogate-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        // (target, must_not_navigate): data: is a content-spoofing vector and
        // chrome:/resource: are privileged internal schemes; all must be denied
        // to content-initiated navigation. javascript: executes in-page without
        // navigating, which is standard browser behavior and out of scope here.
        for target in [
            "data:text/html,<title>datapage</title>data-probe",
            "chrome://version",
            "resource://gre-resources/",
        ] {
            let tab = TabId::new();
            engine
                .create_tab(
                    tab,
                    &format!("{base}second.html"),
                    PhysicalSize::new(320, 240),
                    1.0,
                )
                .expect("create tab");
            wait_for_complete(&mut engine, tab);
            evaluate(
                &mut engine,
                tab,
                &format!("try{{window.location.href={target:?}}}catch(e){{}};'ok'"),
            );
            let shared = engine.shared();
            let deadline = Instant::now() + Duration::from_secs(3);
            let mut navigated = false;
            while Instant::now() < deadline {
                engine.spin();
                for event in shared.drain_events() {
                    if let EngineEvent::UrlChanged { tab: t, url } = event {
                        navigated |= t == tab && !url.starts_with("http");
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            assert!(
                !navigated,
                "content-initiated navigation to {target} was not denied"
            );
            let title = evaluate(&mut engine, tab, "document.title");
            assert!(
                matches!(&title, JSValue::String(t) if t == "second fixture"),
                "page was replaced by {target}: {title:?}"
            );
            engine.close_tab(tab);
        }
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_file_protocol_is_denied_to_web_content_but_not_embedder() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-filegate-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(
                tab,
                &format!("{}file-link.html", base),
                PhysicalSize::new(320, 240),
                1.0,
            )
            .expect("create tab");
        wait_for_complete(&mut engine, tab);

        // Content-initiated file: navigation must never read local files into a
        // web page, matching the reference-browser filesystem boundary.
        evaluate(
            &mut engine,
            tab,
            "window.location.href = 'file:///etc/passwd'; 'triggered'",
        );
        let shared = engine.shared();
        let deadline = Instant::now() + Duration::from_secs(4);
        let mut file_url_reached = false;
        let mut blocked = false;
        while Instant::now() < deadline {
            engine.spin();
            for event in shared.drain_events() {
                match event {
                    EngineEvent::UrlChanged {
                        tab: event_tab,
                        url,
                    } if event_tab == tab => {
                        if url.starts_with("file:") {
                            file_url_reached = true;
                        }
                    }
                    EngineEvent::NavigationBlocked { url, .. } if url.starts_with("file:") => {
                        blocked = true;
                    }
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            !file_url_reached,
            "content-initiated file: navigation reached a local file"
        );
        assert!(
            blocked,
            "content-initiated file: navigation was not reported as blocked"
        );

        // Embedder-initiated file: loads (user typing a file URL) stay allowed.
        engine
            .navigate(tab, "file:///etc/hostname")
            .expect("embedder navigate");
        let deadline = Instant::now() + Duration::from_secs(6);
        let mut embedder_file_reached = false;
        while Instant::now() < deadline && !embedder_file_reached {
            engine.spin();
            for event in shared.drain_events() {
                if let EngineEvent::UrlChanged {
                    tab: event_tab,
                    url,
                } = event
                {
                    embedder_file_reached |= event_tab == tab && url.starts_with("file:");
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(
            embedder_file_reached,
            "embedder-initiated file: navigation was unexpectedly denied"
        );
        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_dark_canvas_fallback_preserves_explicit_author_background() {
        let base = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-canvas-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        engine.theme(true);

        let unstyled = TabId::new();
        engine
            .create_tab(
                unstyled,
                &format!("{base}unstyled-probe.html"),
                PhysicalSize::new(640, 480),
                1.0,
            )
            .expect("create unstyled tab");
        wait_for_complete(&mut engine, unstyled);
        spin_until(&mut engine, |engine| {
            matches!(
                evaluate(
                    engine,
                    unstyled,
                    "window.getComputedStyle(document.body).backgroundColor"
                ),
                JSValue::String(ref color) if color == "rgb(28, 27, 34)"
            )
        });

        let explicit = TabId::new();
        engine
            .create_tab(
                explicit,
                &format!("{base}explicit-white.html"),
                PhysicalSize::new(640, 480),
                1.0,
            )
            .expect("create explicit-white tab");
        wait_for_complete(&mut engine, explicit);
        for _ in 0..40 {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }
        let explicit_color = evaluate(
            &mut engine,
            explicit,
            "window.getComputedStyle(document.body).backgroundColor",
        );
        assert!(
            matches!(explicit_color, JSValue::String(ref color) if color == "rgb(255, 255, 255)"),
            "explicit author background was overridden: {explicit_color:?}"
        );
        engine.close_tab(explicit);
        engine.close_tab(unstyled);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_theme_reaches_existing_and_new_tabs_and_zoom_applies() {
        let base = fixture_server();
        let url = format!("{}/theme-probe.html", base.trim_end_matches('/'));
        let root = std::env::temp_dir().join(format!("zen-theme-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let first = TabId::new();
        engine
            .create_tab(first, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create first tab");
        wait_for_complete(&mut engine, first);

        // Default (light): the media query is false.
        let probe = evaluate(
            &mut engine,
            first,
            "window.matchMedia('(prefers-color-scheme: dark)').matches",
        );
        assert!(
            matches!(probe, JSValue::Boolean(false)),
            "default should be light, got {probe:?}"
        );

        // Explicit dark reaches the existing tab.
        engine.theme(true);
        let shared = engine.shared();
        spin_until(&mut engine, |engine| {
            matches!(
                evaluate(
                    engine,
                    first,
                    "window.matchMedia('(prefers-color-scheme: dark)').matches"
                ),
                JSValue::Boolean(true)
            )
        });

        // A tab created after the theme was set starts dark too, without any
        // further theme() call — regression for "only existing tabs receive theme".
        let second = TabId::new();
        engine
            .create_tab(second, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create second tab");
        wait_for_complete(&mut engine, second);
        let probe_new = evaluate(
            &mut engine,
            second,
            "window.matchMedia('(prefers-color-scheme: dark)').matches",
        );
        assert!(
            matches!(probe_new, JSValue::Boolean(true)),
            "new tab should inherit dark theme, got {probe_new:?}"
        );

        // Page zoom changes layout metrics.
        let width_before = evaluate(&mut engine, second, "window.innerWidth");
        engine.zoom(second, 1.5);
        let width_after = evaluate(&mut engine, second, "window.innerWidth");
        if let (JSValue::Number(before), JSValue::Number(after)) = (&width_before, &width_after) {
            assert!(
                after < before,
                "150% zoom should shrink CSS viewport width: {before} -> {after}"
            );
        } else {
            panic!("innerWidth not numeric: {width_before:?} / {width_after:?}");
        }
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
        let _ = shared;
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_fullscreen_events_reach_embedder() {
        let url = format!("{}/basic.html", fixture_server().trim_end_matches('/'));
        let root = std::env::temp_dir().join(format!("zen-fs-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        wait_for_complete(&mut engine, tab);
        let shared = engine.shared();

        // requestFullscreen requires transient activation; produce it with a real click.
        let point = WebViewPoint::Page(euclid::Point2D::new(400.0, 300.0));
        for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
            assert!(engine.input(
                tab,
                InputEvent::MouseButton(MouseButtonEvent::new(action, MouseButton::Primary, point))
            ));
        }
        // Let the input events actually reach the script thread so the click
        // counts as transient activation before requestFullscreen is evaluated.
        let activation_deadline = Instant::now() + Duration::from_secs(2);
        while Instant::now() < activation_deadline {
            engine.spin();
            thread::sleep(Duration::from_millis(10));
        }
        evaluate(&mut engine, tab, "document.body.requestFullscreen()");
        let entered = wait_for_fullscreen_event(&mut engine, &shared, tab, true);
        assert!(entered, "fullscreen enter event never reached embedder");

        evaluate(&mut engine, tab, "document.exitFullscreen()");
        let exited = wait_for_fullscreen_event(&mut engine, &shared, tab, false);
        assert!(exited, "fullscreen exit event never reached embedder");
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    fn wait_for_fullscreen_event(
        engine: &mut EngineRuntime,
        shared: &std::rc::Rc<zen_engine::SharedEngineState>,
        tab: TabId,
        target: bool,
    ) -> bool {
        let deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < deadline {
            engine.spin();
            for event in shared.drain_events() {
                if let EngineEvent::FullscreenChanged {
                    tab: event_tab,
                    fullscreen,
                } = event
                    && event_tab == tab
                    && fullscreen == target
                {
                    return true;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        false
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_beforeunload_stay_and_leave_gate_navigation() {
        let url = format!("{}/unload.html", fixture_server().trim_end_matches('/'));
        let root = std::env::temp_dir().join(format!("zen-unload-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        wait_for_complete(&mut engine, tab);
        let shared = engine.shared();

        // First attempt: JS-initiated navigation must surface a beforeunload request
        // to the embedder instead of being unconditionally allowed.
        click_link(&mut engine, tab);
        let request = {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut found = None;
            while Instant::now() < deadline && found.is_none() {
                engine.spin();
                if let Some((request_tab, request)) = shared.take_unload_request() {
                    assert_eq!(request_tab, tab);
                    found = Some(request);
                }
                thread::sleep(Duration::from_millis(10));
            }
            found.expect("beforeunload request never reached the embedder")
        };

        // Stay: deny keeps the original document loaded.
        request.deny();
        thread::sleep(Duration::from_millis(500));
        for _ in 0..20 {
            engine.spin();
            thread::sleep(Duration::from_millis(20));
        }
        let url = evaluate(&mut engine, tab, "window.location.pathname");
        assert!(
            matches!(&url, JSValue::String(value) if value.contains("unload.html")),
            "denied unload should keep original document, got {url:?}"
        );

        // Second attempt: allow navigates away.
        click_link(&mut engine, tab);
        let request = {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut found = None;
            while Instant::now() < deadline && found.is_none() {
                engine.spin();
                if let Some((_, request)) = shared.take_unload_request() {
                    found = Some(request);
                }
                thread::sleep(Duration::from_millis(10));
            }
            found.expect("second beforeunload request never reached the embedder")
        };
        request.allow();
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            engine.spin();
            let url = evaluate(&mut engine, tab, "window.location.pathname");
            if matches!(&url, JSValue::String(value) if value.contains("second.html")) {
                break;
            }
            assert!(Instant::now() < deadline, "allowed unload never navigated");
            thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_find_count_and_selection_stepping() {
        let url = format!("{}/find.html", fixture_server().trim_end_matches('/'));
        let root = std::env::temp_dir().join(format!("zen-find-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        wait_for_complete(&mut engine, tab);

        let count = evaluate(&mut engine, tab, &zen_ui::find_count_script("match"));
        assert!(
            matches!(count, JSValue::Number(n) if n == 3.0),
            "expected 3 matches, got {count:?}"
        );
        let zero = evaluate(&mut engine, tab, &zen_ui::find_count_script("zzzzz"));
        assert!(matches!(zero, JSValue::Number(n) if n == 0.0));
        let empty = evaluate(&mut engine, tab, &zen_ui::find_count_script(""));
        assert!(matches!(empty, JSValue::Number(n) if n == 0.0));

        let stepped = evaluate(&mut engine, tab, &zen_ui::find_step_script("match", false));
        assert!(
            matches!(stepped, JSValue::Number(n) if n == 3.0),
            "stepping returned {stepped:?}"
        );
        let selected = evaluate(&mut engine, tab, "document.getSelection().toString()");
        assert!(
            matches!(&selected, JSValue::String(text) if text == "match"),
            "selection after first step: {selected:?}"
        );
        let index = evaluate(&mut engine, tab, "window.__zenFind.i");
        assert!(
            matches!(index, JSValue::Number(n) if n == 0.0),
            "first index {index:?}"
        );

        evaluate(&mut engine, tab, &zen_ui::find_step_script("match", false));
        let index = evaluate(&mut engine, tab, "window.__zenFind.i");
        assert!(
            matches!(index, JSValue::Number(n) if n == 1.0),
            "second index {index:?}"
        );

        evaluate(&mut engine, tab, &zen_ui::find_step_script("match", true));
        let index = evaluate(&mut engine, tab, "window.__zenFind.i");
        assert!(
            matches!(index, JSValue::Number(n) if n == 0.0),
            "backwards index {index:?}"
        );

        // wrap-around forward from the last match returns to the first
        evaluate(&mut engine, tab, &zen_ui::find_step_script("match", true));
        evaluate(&mut engine, tab, &zen_ui::find_step_script("match", true));
        evaluate(&mut engine, tab, &zen_ui::find_step_script("match", true));
        let index = evaluate(&mut engine, tab, "window.__zenFind.i");
        assert!(
            matches!(index, JSValue::Number(n) if n == 0.0),
            "wrap index {index:?}"
        );

        // stepping to the tail match scrolls it into view
        evaluate(&mut engine, tab, &zen_ui::find_step_script("match", true));
        evaluate(&mut engine, tab, &zen_ui::find_step_script("match", true));
        let scroll = evaluate(&mut engine, tab, "window.scrollY");
        assert!(
            matches!(scroll, JSValue::Number(y) if y > 100.0),
            "tail match did not scroll into view: {scroll:?}"
        );
        let selected_tail = evaluate(&mut engine, tab, "document.getSelection().toString()");
        assert!(matches!(&selected_tail, JSValue::String(text) if text == "match"));

        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }
    include!("../../../fixtures/tls_der.rs");

    fn tls_fixture_server() -> String {
        use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
        use std::sync::Arc;
        let cert = CertificateDer::from(TLS_CERT_DER.to_vec());
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(TLS_KEY_DER.to_vec()));
        let config = rustls::ServerConfig::builder_with_provider(
            rustls::crypto::aws_lc_rs::default_provider().into(),
        )
        .with_safe_default_protocol_versions()
        .expect("tls protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![cert], key)
        .expect("self-signed fixture server config");
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").expect("bind tls fixture server");
        let address = listener.local_addr().expect("tls fixture server address");
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(stream) = stream else { continue };
                let config = Arc::clone(&config);
                thread::spawn(move || {
                    let Ok(mut conn) = rustls::ServerConnection::new(config) else {
                        return;
                    };
                    let mut stream = stream;
                    let mut tls = rustls::Stream::new(&mut conn, &mut stream);
                    let mut request = [0_u8; 4096];
                    if tls.read(&mut request).is_ok() {
                        let body = "<!doctype html><title>tls fixture</title>tls";
                        let response = format!(
                            "HTTP/1.1 200 OK\r\ncontent-type: text/html\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                            body.len(),
                            body
                        );
                        let _ = tls.write_all(response.as_bytes());
                    }
                });
            }
        });
        format!("https://{address}/")
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_remote_gate_blocks_navigation_and_redirect_but_not_subresources() {
        let url = format!(
            "{}/external-probe.html",
            fixture_server().trim_end_matches('/')
        );
        let root = std::env::temp_dir().join(format!("zen-gate-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        // Collect every event emitted while the page loads: wait_for_complete
        // would drain and discard the ResourceBlocked events this test asserts on.
        let shared = engine.shared();
        let mut collected = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut complete = false;
        while Instant::now() < deadline && !complete {
            engine.spin();
            for event in shared.drain_events() {
                if let EngineEvent::LoadChanged {
                    tab: event_tab,
                    status,
                } = &event
                    && *event_tab == tab
                    && matches!(status, zen_engine::EngineLoadStatus::Complete)
                {
                    complete = true;
                }
                collected.push(event);
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(complete, "probe page did not reach LoadStatus::Complete");
        let probe_deadline = Instant::now() + Duration::from_secs(15);
        let mut probe_settled = false;
        while Instant::now() < probe_deadline && !probe_settled {
            engine.spin();
            collected.extend(shared.drain_events());
            let settled = evaluate(
                &mut engine,
                tab,
                "typeof window.probe === 'object' && window.probe.img !== 'pending' && window.probe.fetch !== 'pending' && window.probe.ws !== 'pending'",
            );
            probe_settled = matches!(settled, JSValue::Boolean(true));
            thread::sleep(Duration::from_millis(10));
        }
        assert!(probe_settled, "probe requests never settled");
        // The probe page issues an <img>, a fetch() and a WebSocket to a remote
        // (non-loopback) host. All remote HTTP(S) resource loads must be blocked.
        let events = collected;
        let subresource_blocks = events
            .iter()
            .filter(|event| matches!(event, EngineEvent::ResourceBlocked { main_frame: false, url, .. } if url.contains("example.com")))
            .count();
        assert!(
            subresource_blocks >= 2,
            "img and fetch to a remote host must be blocked at the resource gate, got {subresource_blocks}: {events:?}"
        );

        // Contrast: a main-frame navigation to the same remote host IS denied.
        engine
            .navigate(tab, "http://example.com/")
            .expect("navigate call itself succeeds");
        let blocked = {
            let deadline = Instant::now() + Duration::from_secs(5);
            let mut found = false;
            while Instant::now() < deadline && !found {
                engine.spin();
                for event in shared.drain_events() {
                    if let EngineEvent::NavigationBlocked { url, .. } = event {
                        found |= url.contains("example.com");
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            found
        };
        assert!(blocked, "remote main-frame navigation was not denied");
        thread::sleep(Duration::from_millis(500));
        engine.spin();
        let location = evaluate(&mut engine, tab, "window.location.hostname");
        assert!(
            matches!(&location, JSValue::String(host) if host == "127.0.0.1"),
            "denied navigation must keep the loopback document, got {location:?}"
        );

        // A loopback redirect whose target is remote must also be denied at the
        // constellation navigation hook.
        let redirect_url = evaluate(&mut engine, tab, "window.location.origin").to_owned();
        let JSValue::String(origin) = redirect_url else {
            panic!("origin not a string")
        };
        engine
            .navigate(tab, &format!("{origin}/redirect-external"))
            .expect("navigate to loopback redirect");
        let redirect_blocked = {
            let deadline = Instant::now() + Duration::from_secs(10);
            let mut found = false;
            while Instant::now() < deadline && !found {
                engine.spin();
                for event in shared.drain_events() {
                    match event {
                        EngineEvent::ResourceBlocked { url, .. }
                        | EngineEvent::NavigationBlocked { url, .. }
                            if url.contains("example.com") =>
                        {
                            found = true;
                        }
                        _ => {}
                    }
                }
                thread::sleep(Duration::from_millis(10));
            }
            found
        };
        assert!(
            redirect_blocked,
            "redirect to a remote target was not blocked"
        );

        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    /// Minimal WebSocket handshake server: accepts TCP connections, records the
    /// peer address class, completes the RFC6455 opening handshake for loopback
    /// peers so a loopback WebSocket can genuinely open, and never leaves the
    /// machine (bound to this host only; the non-loopback target is the
    /// machine's own primary address).
    fn ws_probe_server() -> (u16, std::sync::Arc<std::sync::Mutex<Vec<std::net::IpAddr>>>) {
        use std::io::{Read as _, Write as _};
        use std::sync::{Arc, Mutex};
        let listener = TcpListener::bind("0.0.0.0:0").expect("bind ws probe");
        let port = listener.local_addr().expect("ws probe addr").port();
        let hits = Arc::new(Mutex::new(Vec::new()));
        let hits_thread = Arc::clone(&hits);
        thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let peer = stream
                    .peer_addr()
                    .map(|addr| addr.ip())
                    .unwrap_or(std::net::IpAddr::V4(std::net::Ipv4Addr::UNSPECIFIED));
                hits_thread.lock().expect("hits lock").push(peer);
                thread::spawn(move || {
                    let mut buf = [0u8; 2048];
                    let Ok(len) = stream.read(&mut buf) else {
                        return;
                    };
                    let request = String::from_utf8_lossy(&buf[..len]).to_string();
                    let key = request
                        .lines()
                        .find_map(|line| {
                            line.to_ascii_lowercase()
                                .starts_with("sec-websocket-key:")
                                .then(|| line.split(':').nth(1).unwrap_or("").trim().to_string())
                        })
                        .unwrap_or_default();
                    if key.is_empty() {
                        return;
                    }
                    use base64::Engine as _;
                    use sha1::Digest as _;
                    let mut hasher = sha1::Sha1::new();
                    hasher.update(key.as_bytes());
                    hasher.update(b"258EAFA5-E914-47DA-95CA-C5AB0DC85B11");
                    let accept =
                        base64::engine::general_purpose::STANDARD.encode(hasher.finalize());
                    let response = format!(
                        "HTTP/1.1 101 Switching Protocols\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Accept: {accept}\r\n\r\n"
                    );
                    let _ = stream.write_all(response.as_bytes());
                    // Hold the connection open so the client WebSocket stays open.
                    thread::sleep(Duration::from_secs(8));
                });
            }
        });
        (port, hits)
    }

    /// The machine's own primary IPv4 address: non-loopback, but still this
    /// machine, so a misbehaving network gate connects back into the local
    /// probe server instead of touching anything external.
    fn primary_ipv4() -> Option<std::net::Ipv4Addr> {
        let sock = std::net::UdpSocket::bind("0.0.0.0:0").ok()?;
        // TEST-NET-1: routing table lookup only, no packet is ever sent.
        sock.connect("192.0.2.1:80").ok()?;
        match sock.local_addr().ok()?.ip() {
            std::net::IpAddr::V4(v4) if !v4.is_loopback() => Some(v4),
            _ => None,
        }
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_remote_websocket_is_denied_but_loopback_works() {
        let Some(primary) = primary_ipv4() else {
            eprintln!("no non-loopback primary IPv4 address; test cannot run hermetically");
            panic!("UNVERIFIED: no non-loopback primary IPv4 on this host");
        };
        let (port, hits) = ws_probe_server();
        let base = fixture_server().trim_end_matches('/').to_string();
        let url = format!("{base}/ws-probe.html?port={port}&host={primary}");
        let root = std::env::temp_dir().join(format!("zen-ws-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        let shared = engine.shared();
        let mut collected = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut settled = false;
        while Instant::now() < deadline && !settled {
            engine.spin();
            collected.extend(shared.drain_events());
            if let Some(JSValue::String(value)) = try_evaluate(
                &mut engine,
                tab,
                "window.wsprobe ? window.wsprobe.loop + '/' + window.wsprobe.remote : 'none'",
            ) {
                let mut parts = value.split('/');
                let loop_state = parts.next().unwrap_or("pending");
                let remote_state = parts.next().unwrap_or("pending");
                settled = loop_state != "pending" && remote_state != "pending";
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(settled, "ws probe never settled");
        eprintln!(
            "ws probe evidence: loop={:?} remote={:?} hits={:?} blocked_events={:?}",
            try_evaluate(&mut engine, tab, "window.wsprobe.loop"),
            try_evaluate(&mut engine, tab, "window.wsprobe.remote"),
            hits.lock().expect("hits lock"),
            collected
                .iter()
                .filter(|event| matches!(event, EngineEvent::ResourceBlocked { .. }))
                .collect::<Vec<_>>()
        );

        // Loopback WebSocket must remain functional: genuinely opened.
        let loop_state = evaluate(&mut engine, tab, "window.wsprobe.loop");
        assert!(
            matches!(&loop_state, JSValue::String(s) if s == "open"),
            "loopback WebSocket must open, got {loop_state:?}"
        );
        assert!(
            hits.lock()
                .expect("hits lock")
                .iter()
                .any(|peer| peer.is_loopback()),
            "loopback handshake never reached the probe server"
        );

        // Non-loopback WebSocket must never connect: no handshake from the
        // machine's primary address, and the remote gate must report the block.
        assert!(
            !hits
                .lock()
                .expect("hits lock")
                .iter()
                .any(|peer| !peer.is_loopback()),
            "non-loopback WebSocket handshake reached the probe server: remote WS gate is open"
        );
        let remote_blocked = collected.iter().any(|event| {
            matches!(event, EngineEvent::ResourceBlocked { url, .. } if url.contains(&primary.to_string()))
        });
        let remote_state = evaluate(&mut engine, tab, "window.wsprobe.remote");
        assert!(
            remote_blocked,
            "no ResourceBlocked event for the non-loopback ws URL (events: {collected:?}); remote state {remote_state:?}"
        );
        assert!(
            matches!(&remote_state, JSValue::String(s) if s == "error"),
            "non-loopback WebSocket must fail, got {remote_state:?}"
        );

        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_invalid_tls_loopback_is_rejected() {
        let url = tls_fixture_server();
        let root = std::env::temp_dir().join(format!("zen-tls-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        // A self-signed certificate must not silently load: either the load fails
        // outright or the complete status never arrives with fixture content.
        let deadline = Instant::now() + Duration::from_secs(10);
        let mut complete = false;
        while Instant::now() < deadline && !complete {
            engine.spin();
            for event in engine.shared().drain_events() {
                if let EngineEvent::LoadChanged {
                    tab: event_tab,
                    status,
                } = event
                    && event_tab == tab
                    && matches!(status, zen_engine::EngineLoadStatus::Complete)
                {
                    complete = true;
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        if complete {
            // If anything completed, it must not be the protected fixture content.
            let title = evaluate(&mut engine, tab, "document.title");
            assert!(
                !matches!(&title, JSValue::String(value) if value == "tls fixture"),
                "self-signed certificate content loaded without error: {title:?}"
            );
        }
        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_history_traversal_preserves_page_state_and_forward() {
        let url = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-history-test-{}", std::process::id()));
        let mut engine = engine(root.clone(), true);
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        wait_for_complete(&mut engine, tab);
        evaluate(
            &mut engine,
            tab,
            "document.getElementById('early').value='state-keep-123'",
        );

        engine
            .navigate(tab, &format!("{url}second.html"))
            .expect("navigate to second fixture");
        wait_for_complete(&mut engine, tab);
        let second_location = evaluate(&mut engine, tab, "location.pathname");
        assert!(matches!(&second_location, JSValue::String(value) if value == "/second.html"));

        assert!(
            engine.go_back(tab),
            "back traversal request was not accepted"
        );
        spin_until(
            &mut engine,
            |engine| matches!(evaluate(engine, tab, "location.pathname"), JSValue::String(value) if value == "/"),
        );
        let preserved = evaluate(&mut engine, tab, "document.getElementById('early').value");
        assert!(
            matches!(&preserved, JSValue::String(value) if value == "state-keep-123"),
            "back traversal did not preserve page state: {preserved:?}"
        );

        assert!(
            engine.go_forward(tab),
            "forward traversal request was not accepted"
        );
        spin_until(
            &mut engine,
            |engine| matches!(evaluate(engine, tab, "location.pathname"), JSValue::String(value) if value == "/second.html"),
        );

        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }
}
