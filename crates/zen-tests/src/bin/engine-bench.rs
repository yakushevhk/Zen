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

fn server() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    thread::spawn(move || {
        for stream in listener.incoming() {
            let Ok(mut stream) = stream else { continue };
            let mut request = [0_u8; 4096];
            let _ = stream.read(&mut request);
            let body = r#"<!doctype html><title>bench</title><body><div id="target" style="width:200px;height:100px;background:#398;animation:pulse 1s infinite alternate">bench</div><style>@keyframes pulse{from{opacity:.35}to{opacity:1}}</style><script>document.addEventListener('mousedown',()=>{document.body.dataset.input='yes'});document.body.dataset.js='yes'</script></body>"#;
            let response = format!(
                "HTTP/1.1 200 OK\r\ncontent-type:text/html\r\ncontent-length:{}\r\nconnection:close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = stream.write_all(response.as_bytes());
        }
    });
    format!("http://{address}/")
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
            return result.unwrap();
        }
        assert!(Instant::now() < deadline, "evaluation timeout");
        thread::sleep(Duration::from_millis(2));
    }
}

fn main() {
    let root = std::env::temp_dir().join(format!("zen-engine-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(&root).unwrap();
    let (sender, _receiver) = unbounded();
    let mut engine = EngineRuntime::new(
        EngineConfig {
            config_dir: root.clone(),
            temporary_storage: true,
            multiprocess: false,
            sandbox: false,
            ..EngineConfig::default()
        },
        sender,
    )
    .unwrap();
    let url = server();
    let shared = engine.shared();
    let mut rows = Vec::new();
    for iteration in 0..3 {
        let tab = TabId::new();
        let create_start = Instant::now();
        engine
            .create_tab(tab, &url, PhysicalSize::new(800, 600), 1.0)
            .unwrap();
        let created_ms = create_start.elapsed().as_secs_f64() * 1000.0;
        let mut first_frame = None;
        let mut complete = None;
        let deadline = Instant::now() + Duration::from_secs(15);
        while Instant::now() < deadline && (first_frame.is_none() || complete.is_none()) {
            engine.spin();
            for event in shared.drain_events() {
                match event {
                    EngineEvent::FrameReady { tab: event_tab } if event_tab == tab => {
                        if first_frame.is_none() {
                            first_frame = Some(create_start.elapsed().as_secs_f64() * 1000.0);
                        }
                    }
                    EngineEvent::LoadChanged {
                        tab: event_tab,
                        status,
                    } if event_tab == tab
                        && matches!(status, zen_engine::EngineLoadStatus::Complete) =>
                    {
                        complete = Some(create_start.elapsed().as_secs_f64() * 1000.0);
                    }
                    EngineEvent::Crashed { reason, .. } => panic!("engine crashed: {reason}"),
                    _ => {}
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
        let point = WebViewPoint::Page(euclid::Point2D::new(30.0, 30.0));
        let input_start = Instant::now();
        for action in [MouseButtonAction::Down, MouseButtonAction::Up] {
            assert!(engine.input(
                tab,
                InputEvent::MouseButton(MouseButtonEvent::new(action, MouseButton::Primary, point))
            ));
        }
        let mut input_ms = None;
        let input_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < input_deadline {
            if matches!(
                evaluate(&mut engine, tab, "document.body.dataset.input==='yes'"),
                JSValue::Boolean(true)
            ) {
                input_ms = Some(input_start.elapsed().as_secs_f64() * 1000.0);
                break;
            }
        }
        let _ = shared.take_frame_timestamps(tab);
        let frame_start = Instant::now();
        while frame_start.elapsed() < Duration::from_millis(1200) {
            engine.spin();
            let _ = shared.drain_events();
            thread::sleep(Duration::from_millis(1));
        }
        let frame_times: Vec<f64> = shared
            .take_frame_timestamps(tab)
            .into_iter()
            .map(|instant| (frame_start.elapsed() - instant.elapsed()).as_secs_f64() * 1000.0)
            .collect();
        let intervals: Vec<f64> = frame_times
            .windows(2)
            .map(|pair| (pair[1] - pair[0]).abs())
            .collect();
        let other = TabId::new();
        engine
            .create_tab(other, &url, PhysicalSize::new(800, 600), 1.0)
            .unwrap();
        let preload_deadline = Instant::now() + Duration::from_secs(10);
        while Instant::now() < preload_deadline {
            engine.spin();
            if shared
                .drain_events()
                .iter()
                .any(|event| matches!(event, EngineEvent::LoadChanged { tab: event_tab, status } if *event_tab == other && matches!(status, zen_engine::EngineLoadStatus::Complete)))
            {
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        engine.set_visible(other, false);
        engine.set_visible(tab, true);
        engine.spin();
        let _ = shared.take_frame_timestamps(other);
        let switch_start = Instant::now();
        engine.set_visible(tab, false);
        engine.set_visible(other, true);
        let mut switch_ms = None;
        let switch_deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < switch_deadline {
            engine.spin();
            if let Some(timestamp) = shared
                .take_frame_timestamps(other)
                .into_iter()
                .find(|timestamp| *timestamp >= switch_start)
            {
                switch_ms = Some(timestamp.duration_since(switch_start).as_secs_f64() * 1000.0);
                break;
            }
            thread::sleep(Duration::from_millis(1));
        }
        rows.push(serde_json::json!({
            "iteration": iteration + 1,
            "create_tab_ms": (created_ms * 100.0).round() / 100.0,
            "preloaded_tab_switch_to_frame_ms": switch_ms.map(|v|(v*100.0).round()/100.0),
            "first_compositor_frame_ms": first_frame.map(|v|(v*100.0).round()/100.0),
            "load_complete_ms": complete.map(|v|(v*100.0).round()/100.0),
            "synthetic_input_to_observable_dom_ms": input_ms.map(|v|(v*100.0).round()/100.0),
            "frames_in_1200ms": frame_times.len(),
            "frame_timestamp_note": "timestamps are recorded when the embedder finishes readback/present, so intervals include embedding overhead",
            "frame_intervals_ms": intervals,
        }));
        engine.close_tab(other);
        engine.close_tab(tab);
    }
    let mut render_rows = Vec::new();
    for pane_count in [1_usize, 2, 4] {
        let size = match pane_count {
            1 => PhysicalSize::new(800, 600),
            2 => PhysicalSize::new(400, 600),
            _ => PhysicalSize::new(400, 300),
        };
        let tabs: Vec<TabId> = (0..pane_count).map(|_| TabId::new()).collect();
        for tab in &tabs {
            engine.create_tab(*tab, &url, size, 1.0).unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(15);
        let mut complete = 0_usize;
        while Instant::now() < deadline && complete < tabs.len() {
            engine.spin();
            for event in shared.drain_events() {
                if matches!(
                    event,
                    EngineEvent::LoadChanged { tab, status }
                        if tabs.contains(&tab) && matches!(status, zen_engine::EngineLoadStatus::Complete)
                ) {
                    complete += 1;
                }
            }
            thread::sleep(Duration::from_millis(1));
        }
        let warmup = Instant::now();
        while warmup.elapsed() < Duration::from_millis(400) {
            engine.spin();
            let _ = shared.drain_events();
            thread::sleep(Duration::from_millis(1));
        }
        let _ = shared.take_render_perf_stats();
        let sample_start = Instant::now();
        while sample_start.elapsed() < Duration::from_millis(1200) {
            engine.spin();
            let _ = shared.drain_events();
            thread::sleep(Duration::from_millis(1));
        }
        let after = shared.take_render_perf_stats();
        let frames = after.frames;
        let pixels = after.pixels;
        let paint_us = after.paint_us;
        let readback_us = after.readback_us;
        let present_us = after.present_us;
        let direct_bgra_frames = after.direct_bgra_frames;
        render_rows.push(serde_json::json!({
            "visible_panes": pane_count,
            "viewport_per_pane": [size.width, size.height],
            "frames": frames,
            "pixels": pixels,
            "paint_us_per_frame": paint_us.checked_div(frames).unwrap_or(0),
            "readback_us_per_frame": readback_us.checked_div(frames).unwrap_or(0),
            "present_us_per_frame": present_us.checked_div(frames).unwrap_or(0),
            "readback_us_per_megapixel": (readback_us * 1_000_000).checked_div(pixels).unwrap_or(0),
            "direct_bgra_frames": direct_bgra_frames,
            "note": "same total 800x600 CSS-pixel workload; GPUI atlas upload timing is outside Servo embedder instrumentation",
        }));
        for tab in tabs {
            engine.close_tab(tab);
        }
    }
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({
            "method": "Servo embedding-level measurements on one controlled loopback page; first_compositor_frame is not spec-compliant FCP; input latency includes the evaluation round trip used to observe it",
            "rows": rows,
            "render_pipeline_rows": render_rows,
        }))
        .unwrap()
    );
    drop(engine);
    let _ = std::fs::remove_dir_all(root);
}
