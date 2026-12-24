//! Engine integration test helpers.

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;
    use std::time::{Duration, Instant};

    use dpi::PhysicalSize;
    use futures::channel::mpsc::unbounded;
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
                let body = include_str!("../fixtures/basic.html");
                let response = format!(
                    "HTTP/1.1 200 OK\r\ncontent-type: text/html; charset=utf-8\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = stream.write_all(response.as_bytes());
            }
        });
        format!("http://{address}/")
    }

    #[test]
    #[ignore = "requires a real display and GL stack; run with cargo test -p zen-tests -- --ignored"]
    fn servo_engine_loads_js_css_and_produces_frames() {
        let url = fixture_server();
        let root = std::env::temp_dir().join(format!("zen-engine-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("create test profile");
        let (sender, _receiver) = unbounded();
        let config = EngineConfig {
            config_dir: root.clone(),
            temporary_storage: true,
            multiprocess: false,
            sandbox: false,
            ..EngineConfig::default()
        };
        let mut engine = EngineRuntime::new(config, sender).expect("create Servo runtime");
        let tab = TabId::new();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .expect("create engine tab");
        let shared = engine.shared();
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut complete = false;
        let mut title_ok = false;
        while Instant::now() < deadline && (!complete || !title_ok || shared.frame(tab).is_none()) {
            engine.spin();
            for event in shared.drain_events() {
                match event {
                    EngineEvent::LoadChanged { status, .. } => {
                        complete |= matches!(status, zen_engine::EngineLoadStatus::Complete)
                    }
                    EngineEvent::TitleChanged { title, .. } => {
                        title_ok |= title.as_deref() == Some("Servo integration OK")
                    }
                    EngineEvent::Crashed { reason, .. } => panic!("engine crashed: {reason}"),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(10));
        }
        assert!(complete, "page did not reach LoadStatus::Complete");
        assert!(title_ok, "JavaScript did not update the document title");
        let frame = shared
            .frame(tab)
            .expect("no compositor frame was read back");
        assert!(
            frame.width() >= 700 && frame.height() >= 500,
            "unexpected frame size {}x{}",
            frame.width(),
            frame.height()
        );
        assert!(
            frame.pixels().any(|pixel| pixel.0[..3] != [0, 0, 0]),
            "frame is entirely black"
        );
        engine.close_tab(tab);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }
}
