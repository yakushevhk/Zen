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
                    _ => (
                        "text/html; charset=utf-8",
                        include_str!("../fixtures/basic.html").to_string(),
                    ),
                };
                let cookie = if path == "/set-cookie" {
                    "Set-Cookie: isolation_server=1; Max-Age=3600; SameSite=Lax\r\n"
                } else {
                    ""
                };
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
        let _ = std::fs::remove_dir_all(&root);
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
            "set-cookie"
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
            "document.cookie.includes('isolation_server=1')",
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
}
