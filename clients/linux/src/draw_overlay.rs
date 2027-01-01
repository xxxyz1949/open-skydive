//! Drawing overlay for the Linux client.
//!
//! `OverlayBackend` mirrors the core `DrawBoard` into
//! `~/.openskydive/draw.json` and starts a small GTK4 + cairo helper
//! (`clients/linux/draw_overlay.py`, written next to the JSON on first use)
//! that paints the snapshot on a transparent, click-through, fullscreen
//! window. It never posts input: drawings work in DryRun, Guide, Background
//! and Drive alike and are acknowledged with `observed.via = "overlay"`.

use std::io::Write;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{SystemTime, UNIX_EPOCH};

use openskydive_client_core::draw::{DrawBackend, DrawBoard, DrawShape};
use serde_json::{Value, json};

const HELPER: &str = include_str!("../draw_overlay.py");
const FADE_MS: f64 = 800.0;

pub struct OverlayBackend {
    json_path: PathBuf,
    helper_path: PathBuf,
    child: Option<Child>,
    seq: u64,
    spawn_helper: bool,
}

impl OverlayBackend {
    /// The real overlay under `$HOME/.openskydive`, spawning the helper on
    /// the first drawing (not at session start).
    pub fn new(home: &str) -> Self {
        let dir = PathBuf::from(home).join(".openskydive");
        let helper_path = std::env::var("OPENSKYDIVE_DRAW_OVERLAY")
            .ok()
            .filter(|s| !s.trim().is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| dir.join("draw-overlay.py"));
        Self::with_paths(dir.join("draw.json"), helper_path, true)
    }

    fn with_paths(json_path: PathBuf, helper_path: PathBuf, spawn_helper: bool) -> Self {
        OverlayBackend {
            json_path,
            helper_path,
            child: None,
            seq: 0,
            spawn_helper,
        }
    }

    fn helper_running(&mut self) -> bool {
        if let Some(child) = self.child.as_mut() {
            match child.try_wait() {
                Ok(None) => return true,
                Ok(Some(_)) | Err(_) => self.child = None,
            }
        }
        false
    }

    fn ensure_helper(&mut self) -> Result<(), String> {
        if !self.spawn_helper || self.helper_running() {
            return Ok(());
        }
        if let Some(parent) = self.helper_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        if let Some(parent) = self.json_path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        let current = std::fs::read(&self.helper_path).ok();
        if current.as_deref() != Some(HELPER.as_bytes()) {
            std::fs::write(&self.helper_path, HELPER).map_err(|e| format!("draw helper: {e}"))?;
        }
        let child = Command::new("python3")
            .arg(&self.helper_path)
            .arg(&self.json_path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("draw helper: {e}"))?;
        self.child = Some(child);
        Ok(())
    }

    /// The JSON snapshot the helper reads. `now` is the session clock in
    /// seconds; `expires_ms` is absolute wall-clock time when the fade-out
    /// finishes (absent for kept drawings and answer cards).
    pub fn snapshot_json(&self, board: &DrawBoard, bounds: [f64; 4], now: f64) -> Value {
        let epoch_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as f64)
            .unwrap_or(0.0);
        let items: Vec<Value> = board
            .items()
            .iter()
            .map(|item| {
                let spec = &item.spec;
                let expires_ms = item.until.map(|until| {
                    let remaining_s = (until - now).max(0.0);
                    epoch_ms + (remaining_s * 1000.0 + FADE_MS)
                });
                json!({
                    "id": item.id,
                    "shape": spec.shape.as_str(),
                    "rect": item.place.rect,
                    "points": item.place.points,
                    "anchor": item.place.anchor,
                    "text": spec.text,
                    "color": spec.color,
                    "width": spec.width,
                    "step": spec.step,
                    "icon": spec.icon,
                    "straight": spec.straight,
                    "keep": spec.keep || spec.shape == DrawShape::Answer,
                    "on_element": item.on_element,
                    "expires_ms": expires_ms,
                    "fade_ms": FADE_MS,
                })
            })
            .collect();
        json!({
            "version": 1,
            "seq": self.seq,
            "screen": { "x": bounds[0], "y": bounds[1], "w": bounds[2], "h": bounds[3] },
            "items": items,
        })
    }

    fn write_snapshot(&mut self, board: &DrawBoard, bounds: [f64; 4], now: f64) -> Result<(), String> {
        self.seq += 1;
        let doc = self.snapshot_json(board, bounds, now);
        if let Some(dir) = self.json_path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| format!("draw snapshot: {e}"))?;
        }
        let tmp = self.json_path.with_extension("json.tmp");
        {
            let mut f = std::fs::File::create(&tmp).map_err(|e| format!("draw snapshot: {e}"))?;
            f.write_all(doc.to_string().as_bytes())
                .map_err(|e| format!("draw snapshot: {e}"))?;
        }
        std::fs::rename(&tmp, &self.json_path).map_err(|e| format!("draw snapshot: {e}"))?;
        Ok(())
    }
}

impl DrawBackend for OverlayBackend {
    fn sync(&mut self, board: &DrawBoard, bounds: [f64; 4], now: f64) -> Result<(), String> {
        self.write_snapshot(board, bounds, now)?;
        if board.is_empty() {
            return Ok(()); // hide/clear through the empty snapshot; do not spawn
        }
        self.ensure_helper()
    }
}

impl Drop for OverlayBackend {
    fn drop(&mut self) {
        // The session clears the board on exit; the helper idles out on its own.
        if let Some(child) = self.child.as_mut() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use openskydive_client_core::draw::{self, DrawShape};
    use openskydive_client_core::fakes;
    use openskydive_client_core::plan::Mapping;
    use openskydive_client_core::privacy::CaptureScope;
    use openskydive_client_core::protocol::Mode;
    use openskydive_client_core::session::{Client, ClientConfig};
    use openskydive_client_core::transport::{Incoming, MemTransport, Transport, mem_pair};
    use std::cell::RefCell;
    use std::rc::Rc;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::Duration;

    fn temp_dir() -> PathBuf {
        static N: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "openskydive-draw-test-{}-{}",
            std::process::id(),
            N.fetch_add(1, Ordering::SeqCst)
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn add_line(board: &mut DrawBoard, line: &str, now: f64) {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        let spec = draw::parse_draw(verb, rest).unwrap();
        let mapping = Mapping {
            region: [0.0, 0.0, 1280.0, 800.0],
            frame: [1280, 800],
        };
        let place = draw::place(&spec, &mapping, [0.0, 0.0, 1280.0, 800.0]).unwrap();
        board.add(spec, place, now, false).unwrap();
    }

    #[test]
    fn snapshot_has_circle_arrow_highlight_and_clear() {
        let dir = temp_dir();
        let json_path = dir.join("draw.json");
        let mut backend = OverlayBackend::with_paths(json_path.clone(), dir.join("helper.py"), false);
        let bounds = [0.0, 0.0, 1280.0, 800.0];
        let mut board = DrawBoard::new();
        add_line(&mut board, "circle 100 100 40", 1.0);
        add_line(&mut board, r#"arrow 10 10 200 100 "Go" straight"#, 1.0);
        add_line(&mut board, r#"highlight 50 60 120 40 @h"#, 1.0);
        backend.sync(&board, bounds, 1.0).unwrap();

        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(doc["seq"], json!(1));
        assert_eq!(doc["screen"]["w"], json!(1280.0));
        let items = doc["items"].as_array().unwrap();
        assert_eq!(items.len(), 3);
        let shapes: Vec<&str> = items.iter().map(|i| i["shape"].as_str().unwrap()).collect();
        assert_eq!(shapes, ["circle", "arrow", "highlight"]);
        let arrow = &items[1];
        assert_eq!(arrow["straight"], json!(true));
        assert_eq!(arrow["text"], json!("Go"));
        assert_eq!(arrow["points"].as_array().unwrap().len(), 2);
        assert!(arrow["expires_ms"].as_f64().is_some());
        // Circle radius 40 -> rect 80x80 around (100,100).
        let circle_rect = items[0]["rect"].as_array().unwrap();
        assert!((circle_rect[2].as_f64().unwrap() - 80.0).abs() < 0.01);

        // Kept drawings never expire; clear empties the helper snapshot.
        add_line(&mut board, r#"box 10 10 50 20 @k keep"#, 2.0);
        backend.sync(&board, bounds, 2.0).unwrap();
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        let kept = doc["items"].as_array().unwrap().iter().find(|i| i["id"] == json!("k")).unwrap();
        assert_eq!(kept["expires_ms"], Value::Null);

        board.clear();
        backend.sync(&board, bounds, 2.0).unwrap();
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(doc["items"].as_array().unwrap().len(), 0);
        assert_eq!(doc["seq"], json!(3));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn erase_and_expired_items_leave_the_snapshot() {
        let dir = temp_dir();
        let json_path = dir.join("draw.json");
        let mut backend = OverlayBackend::with_paths(json_path.clone(), dir.join("helper.py"), false);
        let bounds = [0.0, 0.0, 1280.0, 800.0];
        let mut board = DrawBoard::new();
        add_line(&mut board, r#"circle 100 100 40 @c keep"#, 1.0);
        add_line(&mut board, "box 300 300 100 50", 1.0);
        board.expire(1.0 + draw::LIFE_S + draw::FADE_S + 0.1);
        assert_eq!(board.items().len(), 1);
        board.erase_id("c");
        assert!(board.is_empty());
        backend.sync(&board, bounds, 10.0).unwrap();
        let doc: Value = serde_json::from_str(&std::fs::read_to_string(&json_path).unwrap()).unwrap();
        assert_eq!(doc["items"].as_array().unwrap().len(), 0);
        // The embedded helper is valid Python with the click-through calls.
        assert!(HELPER.contains("set_input_region"));
        assert!(HELPER.contains("def on_draw"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parses_and_exposes_all_shape_names() {
        // The helper's shape names must match DrawShape::as_str.
        for shape in [
            DrawShape::Box,
            DrawShape::Highlight,
            DrawShape::Circle,
            DrawShape::Ellipse,
            DrawShape::Line,
            DrawShape::Arrow,
            DrawShape::Stroke,
            DrawShape::Step,
            DrawShape::Label,
            DrawShape::Card,
            DrawShape::Text,
            DrawShape::Pen,
            DrawShape::Marker,
            DrawShape::Erase,
            DrawShape::Answer,
            DrawShape::Clear,
        ] {
            assert!(HELPER.contains(&format!("\"{}\"", shape.as_str())) || shape == DrawShape::Clear || shape == DrawShape::Erase);
        }
    }

    const APP: openskydive_client_core::privacy::TargetBinding =
        openskydive_client_core::privacy::TargetBinding { pid: 42, start_time: 1 };
    const T: Duration = Duration::from_millis(200);

    struct RecordingDraw {
        snapshots: Rc<RefCell<Vec<Vec<String>>>>,
    }

    impl DrawBackend for RecordingDraw {
        fn sync(&mut self, board: &DrawBoard, _bounds: [f64; 4], _now: f64) -> Result<(), String> {
            self.snapshots
                .borrow_mut()
                .push(board.items().iter().map(|i| i.spec.shape.as_str().to_string()).collect());
            Ok(())
        }
    }

    /// Next text event on the scripted brain side, skipping binary frames.
    fn next_event(brain: &mut MemTransport) -> (String, Value) {
        loop {
            match brain.recv(T).unwrap().expect("client sent nothing") {
                Incoming::Text(t) => {
                    let v: Value = serde_json::from_str(&t).unwrap();
                    return (v["type"].as_str().unwrap().to_string(), v["data"].clone());
                }
                Incoming::Binary(_) => continue,
                Incoming::Closed => panic!("closed"),
            }
        }
    }

    /// Drain whatever the client sent, returning the events as (type, data).
    fn drain(brain: &mut MemTransport) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        while let Some(inc) = brain.recv(Duration::from_millis(10)).unwrap() {
            if let Incoming::Text(t) = inc {
                let v: Value = serde_json::from_str(&t).unwrap();
                out.push((v["type"].as_str().unwrap().to_string(), v["data"].clone()));
            }
        }
        out
    }

    fn start_session(mode: Mode, private: bool) -> (Client<MemTransport>, MemTransport, fakes::FakeHandles, Rc<RefCell<Vec<Vec<String>>>>) {
        let (client_end, mut brain) = mem_pair();
        let created = r#"{"type":"session.created","id":"e","session":"s_1","ts":1.0,"data":{"session":"s_1","brain":"openskydive/0.2"}}"#;
        brain.send_text(created.into()).unwrap();
        let (backends, handles) = fakes::backends(private.then_some(APP));
        let mut cfg = ClientConfig::new("openskydive-linux/0.1");
        cfg.mode = mode;
        cfg.drive_consent = mode == Mode::Drive;
        if private {
            cfg.scope = CaptureScope::Private {
                display: 1,
                binding: APP,
                name: "FixtureApp".into(),
            };
        }
        let mut c = Client::new(cfg, client_end, backends);
        let snapshots = Rc::new(RefCell::new(Vec::new()));
        c.set_draw_backend(Box::new(RecordingDraw {
            snapshots: snapshots.clone(),
        }));
        c.start(Duration::from_secs(1)).unwrap();
        let (kind, create) = next_event(&mut brain);
        assert_eq!(kind, "session.create");
        assert!(
            create["capabilities"].as_array().unwrap().contains(&json!("draw")),
            "draw capability is always sent: {create}"
        );
        assert_eq!(create["capabilities"].as_array().unwrap().contains(&json!("ax.elements")), private);
        (c, brain, handles, snapshots)
    }

    #[test]
    fn drawing_works_in_dry_run_guide_and_drive_without_posting() {
        for mode in [Mode::DryRun, Mode::Guide, Mode::Drive] {
            let (mut c, mut brain, h, snaps) = start_session(mode, false);
            assert!(c.capture_once().unwrap());
            drain(&mut brain);
            brain
                .send_text(
                    json!({
                        "type": "computer.commands", "id": "evt_b", "session": "s_1", "ts": 1.0,
                        "data": {"cmds": [
                            {"cmd_id": "d1", "line": "circle 100 100 40", "frame_seq": 1, "mode": mode.as_str()},
                            {"cmd_id": "d2", "line": "arrow 10 10 200 100 \"Go\" straight", "frame_seq": 1, "mode": mode.as_str()},
                            {"cmd_id": "d3", "line": "highlight 50 60 120 40 @h", "frame_seq": 1, "mode": mode.as_str()}
                        ]}
                    })
                    .to_string(),
                )
                .unwrap();
            c.pump(T).unwrap();
            let (kind, data) = next_event(&mut brain);
            assert_eq!(kind, "computer.command.results");
            let results = data["results"].as_array().unwrap();
            assert_eq!(results.len(), 3, "{results:?}");
            for r in results {
                assert_eq!(r["ok"], json!(true), "{mode:?} {r}");
                assert_eq!(r["observed"]["via"], json!("overlay"));
            }
            assert_eq!(c.draw_board().items().len(), 3);
            assert!(h.posted.borrow().is_empty(), "drawing never posts input ({mode:?})");
            assert!(h.acted.borrow().is_empty());
            assert_eq!(snaps.borrow().last().unwrap().len(), 3);

            // clear empties the board and notifies the backend.
            brain
                .send_text(
                    json!({
                        "type": "computer.commands", "id": "evt_b", "session": "s_1", "ts": 1.0,
                        "data": {"cmds": [{"cmd_id": "d4", "line": "clear", "frame_seq": 1, "mode": mode.as_str()}]}
                    })
                    .to_string(),
                )
                .unwrap();
            c.pump(T).unwrap();
            let (_, data) = next_event(&mut brain);
            assert_eq!(data["results"][0]["observed"]["via"], json!("overlay"));
            assert!(c.draw_board().is_empty());
            assert!(snaps.borrow().last().unwrap().is_empty());
        }
    }

    #[test]
    fn element_drawing_resolves_the_table_and_follows_the_element() {
        let (mut c, mut brain, h, _snaps) = start_session(Mode::Guide, true);
        h.tree
            .borrow_mut()
            .push(openskydive_client_core::privacy::AxNode {
                role: "button".into(),
                title: Some("Search".into()),
                enabled: true,
                owner: Some(APP),
                rect: [600, 300, 80, 30],
                ..Default::default()
            });
        assert!(c.capture_once().unwrap());
        let events = drain(&mut brain);
        let table = events
            .iter()
            .find(|(k, _)| k == "ax.elements")
            .map(|(_, d)| d["table"].as_str().unwrap().to_string())
            .expect("element table sent");
        brain
            .send_text(
                json!({
                    "type": "computer.commands", "id": "evt_b", "session": "s_1", "ts": 1.0,
                    "data": {"cmds": [
                        {"cmd_id": "d1", "line": "box #1 \"Search\"", "frame_seq": 1, "mode": "guide",
                         "element": {"table": table, "n": 1}},
                        {"cmd_id": "d2", "line": "box #1", "frame_seq": 1, "mode": "guide",
                         "element": {"table": "t9", "n": 1}}
                    ]}
                })
                .to_string(),
            )
            .unwrap();
        c.pump(T).unwrap();
        let (_, data) = next_event(&mut brain);
        let results = data["results"].as_array().unwrap();
        assert_eq!(results[0]["ok"], json!(true), "{results:?}");
        assert_eq!(results[0]["observed"]["via"], json!("overlay"));
        assert_eq!(results[1]["error"], json!("stale_target"));
        assert_eq!(c.draw_board().items().len(), 1);

        // The element moved; a circle #1 follows it to the new rectangle.
        h.tree.borrow_mut()[0].rect = [300, 200, 100, 40];
        brain
            .send_text(
                json!({
                    "type": "computer.commands", "id": "evt_b", "session": "s_1", "ts": 1.0,
                    "data": {"cmds": [
                        {"cmd_id": "d3", "line": "circle #1", "frame_seq": 1, "mode": "guide",
                         "element": {"table": table, "n": 1}}
                    ]}
                })
                .to_string(),
            )
            .unwrap();
        c.pump(T).unwrap();
        let (_, data) = next_event(&mut brain);
        assert_eq!(data["results"][0]["ok"], json!(true), "{data}");
        let items = c.draw_board().items();
        assert_eq!(items.len(), 2);
        let circle = &items[1];
        assert_eq!(circle.spec.shape, DrawShape::Circle);
        assert!(circle.on_element);
        // Element center in frame px: (350, 220); region [92, 92, 816, 516], frame 1280x800.
        let cx = 92.0 + 350.5 * (816.0 / 1280.0);
        let cy = 92.0 + 220.5 * (516.0 / 800.0);
        let r = &circle.place.rect;
        assert!(((r[0] + r[2] / 2.0) - cx).abs() < 0.5, "{r:?} vs {cx}");
        assert!(((r[1] + r[3] / 2.0) - cy).abs() < 0.5, "{r:?} vs {cy}");
        assert!(h.posted.borrow().is_empty());
    }
}
