//! Voice mode for the Linux client.
//!
//! The launcher starts the session; the microphone is armed right away.
//! Speech is detected by an energy VAD (`audio::Vad`), streamed to the brain
//! as AudioIn frames, and `input.audio.end` ends the utterance. The brain
//! transcribes locally, plans and drives the task; when the task finishes the
//! microphone is armed again, so the session keeps listening until Ctrl+Esc
//! (the stop shortcut) stops it all. The talk shortcut pauses/resumes
//! listening, or ends the utterance early while speaking.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::TryRecvError;
use std::sync::Arc;
use std::time::{Duration, Instant};

use openskydive_client_core::privacy::CaptureScope;
use openskydive_client_core::protocol::{BrainEvent, LiveRole};
use openskydive_client_core::runner::{Args, FAKE_TARGET};
use openskydive_client_core::safety::ConfirmPolicy;
use openskydive_client_core::session::{Client, ClientConfig};
use openskydive_client_core::transport::WsTransport;

use crate::audio::{self, Vad, VadEvent};
use crate::player::AudioPlayer;
use crate::{real_backends, require_monitor, user_monitor, CLIENT_NAME};

/// Removes ~/.openskydive/client.pid on exit (any path).
struct PidGuard {
    path: std::path::PathBuf,
}

impl Drop for PidGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.path);
    }
}

/// What the voice loop should print/notify/speak after a status update; the
/// status fields themselves were already updated and flushed.
#[derive(Debug, Clone, PartialEq, Eq)]
enum UiUpdate {
    None,
    /// A user partial transcript: print `… text`.
    Partial(String),
    /// A user final transcript or a task title: notify + print received.
    Heard(String),
    /// New agent text: print/notify/speak like a `say` line.
    Agent(String),
}

/// Mirrors the voice session into ~/.openskydive/voice-status.json for the
/// OpenCode TUI plugin (what was heard, that it was received, what was said,
/// and the live partial transcript while the user speaks).
struct Status {
    home: String,
    seq: u64,
    state: String,
    heard: Option<String>,
    partial: Option<String>,
    said: Option<String>,
    error: Option<String>,
    /// Last user text announced via final transcript or task title; a
    /// TaskUpdated with the same title does not notify/print twice.
    last_notified: Option<String>,
    /// Last `say` event text, to dedupe agent live transcripts against it.
    last_say: Option<String>,
    /// Last raw cumulative agent transcript seen, and the last full text
    /// announced from a transcript.
    agent_seen: String,
    last_agent_announced: Option<String>,
}

impl Status {
    fn new(home: &str) -> Self {
        Status {
            home: home.to_string(),
            seq: 0,
            state: "listening".into(),
            heard: None,
            partial: None,
            said: None,
            error: None,
            last_notified: None,
            last_say: None,
            agent_seen: String::new(),
            last_agent_announced: None,
        }
    }

    fn flush(&mut self) {
        self.seq += 1;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0);
        let doc = serde_json::json!({
            "seq": self.seq,
            "state": self.state,
            "heard": self.heard,
            "partial": self.partial,
            "said": self.said,
            "error": self.error,
            "pid": std::process::id(),
            "updated": now,
        });
        let dir = std::path::PathBuf::from(&self.home).join(".openskydive");
        let _ = std::fs::create_dir_all(&dir);
        let path = dir.join("voice-status.json");
        let tmp = dir.join("voice-status.json.tmp");
        if std::fs::write(&tmp, doc.to_string()).is_ok() {
            let _ = std::fs::rename(&tmp, &path);
        }
    }

    fn set_state(&mut self, state: &str) {
        self.state = state.into();
        self.flush();
    }

    fn error(&mut self, message: &str) {
        self.error = Some(message.to_string());
        self.partial = None;
        self.flush();
    }

    /// User `live.transcript`: partials update `partial`, the final clears it
    /// and becomes `heard`. `last_notified` makes the following TaskUpdated
    /// with the same title a no-op for notifications/printing.
    fn user_transcript(&mut self, text: &str, final_: bool) -> UiUpdate {
        let text = text.trim();
        if text.is_empty() {
            if final_ && self.partial.take().is_some() {
                self.flush();
            }
            return UiUpdate::None;
        }
        if !final_ {
            if self.partial.as_deref() == Some(text) {
                return UiUpdate::None;
            }
            self.partial = Some(text.to_string());
            self.flush();
            return UiUpdate::Partial(text.to_string());
        }
        self.partial = None;
        self.heard = Some(text.to_string());
        self.last_notified = Some(text.to_string());
        self.flush();
        UiUpdate::Heard(text.to_string())
    }

    /// Task title from `task.updated`: same as the last notified heard text
    /// is skipped; a different title replaces `heard` and is announced.
    fn task_title(&mut self, title: &str) -> UiUpdate {
        let title = title.trim();
        if title.is_empty() || self.last_notified.as_deref() == Some(title) {
            return UiUpdate::None;
        }
        self.partial = None;
        self.heard = Some(title.to_string());
        self.last_notified = Some(title.to_string());
        self.flush();
        UiUpdate::Heard(title.to_string())
    }

    /// `say` event: announce it unless an agent transcript already announced
    /// the exact same text. Always record it to dedupe later transcripts.
    fn say(&mut self, text: &str) -> UiUpdate {
        let text = text.trim();
        if text.is_empty() {
            return UiUpdate::None;
        }
        self.last_say = Some(text.to_string());
        if self.last_agent_announced.as_deref() == Some(text) {
            return UiUpdate::None;
        }
        self.said = Some(text.to_string());
        self.flush();
        UiUpdate::Agent(text.to_string())
    }

    /// Agent `live.transcript` (cumulative text): when it adds new text that
    /// was not already said by a `say` event, act like `say` with the new part.
    fn agent_transcript(&mut self, text: &str, _final: bool) -> UiUpdate {
        let text = text.trim();
        if text.is_empty() || text == self.agent_seen {
            return UiUpdate::None;
        }
        let new = if !self.agent_seen.is_empty() && text.starts_with(&self.agent_seen) {
            let rest = text[self.agent_seen.len()..].trim();
            if rest.is_empty() {
                return UiUpdate::None;
            }
            rest.to_string()
        } else if !self.agent_seen.is_empty() && self.agent_seen.starts_with(text) {
            return UiUpdate::None; // shorter cumulative snapshot: no new text
        } else {
            text.to_string()
        };
        self.agent_seen = text.to_string();
        if self.last_agent_announced.as_deref() == Some(text) {
            return UiUpdate::None;
        }
        if let Some(say) = self.last_say.as_deref() {
            let say = say.trim();
            if say == text || say.starts_with(text) || say.ends_with(&new) {
                self.last_agent_announced = Some(text.to_string());
                return UiUpdate::None;
            }
        }
        self.last_agent_announced = Some(text.to_string());
        self.said = Some(text.to_string());
        self.flush();
        UiUpdate::Agent(new)
    }
}

fn announce_agent(text: &str) {
    eprintln!("skydive: {text}");
    notify("Skydive", text);
    speak(text);
}

/// Desktop notification (visible even when OpenCode is not focused).
fn notify(summary: &str, body: &str) {
    let body = body.trim();
    if body.is_empty() {
        return;
    }
    let _ = std::process::Command::new("notify-send")
        .args(["-a", "OpenSkydive", "-t", "5000", "--", summary, body])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn();
}

/// True for Han/CJK characters: Chinese text is read with the Mandarin voice
/// (`cmn`), everything else with English (`en`).
fn is_cjk(c: char) -> bool {
    matches!(
        c as u32,
        0x3400..=0x4DBF       // CJK Unified Ideographs Extension A
        | 0x4E00..=0x9FFF     // CJK Unified Ideographs
        | 0xF900..=0xFAFF     // CJK Compatibility Ideographs
        | 0x20000..=0x2A6DF   // Extension B
        | 0x2A700..=0x2B73F   // Extension C
        | 0x2B740..=0x2B81F   // Extension D
        | 0x2B820..=0x2CEAF   // Extension E
        | 0x2CEB0..=0x2EBEF   // Extension F
        | 0x30000..=0x3134F   // Extension G
    )
}

/// espeak-ng voice for a reply: `cmn` when it contains CJK characters, else `en`.
fn tts_voice(text: &str) -> &'static str {
    if text.chars().any(is_cjk) { "cmn" } else { "en" }
}

/// The agent's `say` lines are spoken aloud: espeak-ng when present, else
/// spd-say (both offline). Never blocks the voice loop.
fn speak(text: &str) {
    let text = text.trim();
    if text.is_empty() {
        return;
    }
    let spawn = |prog: &str, args: &[&str]| {
        std::process::Command::new(prog)
            .args(args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .is_ok()
    };
    if spawn("espeak-ng", &["-s", "170", "-v", tts_voice(text), text]) {
        return;
    }
    let _ = spawn("spd-say", &["-w", text]);
}

/// Ctrl+Space while a session runs: the hotkey daemon writes a line to
/// ~/.openskydive/talk.fifo; a reader thread counts presses for the loop.
fn spawn_talk_fifo(home: &str) -> Arc<AtomicUsize> {
    let dir = std::path::PathBuf::from(home).join(".openskydive");
    let _ = std::fs::create_dir_all(&dir);
    let path = dir.join("talk.fifo");
    let _ = std::fs::remove_file(&path);
    let _ = std::process::Command::new("mkfifo")
        .arg(&path)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status();
    let counter = Arc::new(AtomicUsize::new(0));
    let c = counter.clone();
    let _ = std::thread::Builder::new()
        .name("openskydive-talk-fifo".into())
        .spawn(move || {
            use std::io::Read;
            loop {
                match std::fs::File::open(&path) {
                    Ok(mut f) => {
                        let mut buf = [0u8; 64];
                        loop {
                            match f.read(&mut buf) {
                                Ok(0) | Err(_) => break,
                                Ok(n) => {
                                    for b in &buf[..n] {
                                        if *b == b'\n' {
                                            c.fetch_add(1, Ordering::SeqCst);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(200)),
                }
            }
        });
    counter
}

pub fn run(a: &Args) -> Result<Vec<String>, String> {
    let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
    let _pid_guard = {
        let path = std::path::PathBuf::from(&home).join(".openskydive").join("client.pid");
        if let Some(dir) = path.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let _ = std::fs::write(&path, std::process::id().to_string());
        PidGuard { path }
    };
    let real = real_backends(a.mode, a.private.as_deref())?;
    let monitor = require_monitor(a.mode, real.monitor)?;
    let talk = monitor.talk_handle();
    let mut cfg = ClientConfig::new(CLIENT_NAME);
    cfg.mode = a.mode;
    cfg.drive_consent = a.consent_drive;
    if a.auto_approve {
        cfg.confirm = ConfirmPolicy::Approve;
    }
    if let Some(name) = &a.private {
        cfg.scope = CaptureScope::Private {
            display: 1,
            binding: real.target.unwrap_or(FAKE_TARGET),
            name: name.clone(),
        };
    }
    let t = WsTransport::connect(&a.brain, Duration::from_secs(5))?;
    let mut c = Client::new(cfg, t, real.backends);
    c.set_draw_backend(Box::new(crate::draw_overlay::OverlayBackend::new(&home)));
    c.set_voice_out(Box::new(AudioPlayer::new()));
    c.set_user_monitor(user_monitor(monitor));
    let created = c.start(Duration::from_secs(5))?;
    let mut out = vec![format!("session {} with {}", created.session, created.brain)];
    c.capture_once()?;

    let mut mic = audio::start()?;
    let mut vad = Vad::new();
    let started = Instant::now();
    let mut pre: Vec<Vec<u8>> = Vec::new();
    let mut armed = true; // the launcher started this session to listen
    let mut transcribing = false; // a sent utterance is being transcribed
    let mut task_running = false; // the brain reported an active task
    let mut current_task: Option<serde_json::Value> = None;
    let fifo_talk = spawn_talk_fifo(&home);
    let mut seen_talk = talk.load(Ordering::SeqCst) + fifo_talk.load(Ordering::SeqCst);
    let mut last_frame = Instant::now();
    let mut status = Status::new(&home);
    status.flush();
    let mut last_task: Option<serde_json::Value> = None;

    eprintln!(
        "voice mode: speak now — the talk shortcut pauses/resumes listening or ends an utterance; Ctrl+Esc stops everything"
    );

    loop {
        c.poll_user()?;
        if c.stopped() {
            break;
        }

        // Talk shortcut presses since the last iteration (drained by poll_user/pump,
        // or written to talk.fifo by the hotkey daemon while a session runs).
        let n = talk.load(Ordering::SeqCst) + fifo_talk.load(Ordering::SeqCst);
        if n != seen_talk {
            seen_talk = n;
            if transcribing {
                eprintln!("transcribing…");
            } else if !armed {
                armed = true;
                pre.clear();
                if task_running {
                    // Resume barge-in listening while the task keeps working.
                    status.set_state("working");
                    eprintln!("barge-in listening: speak now");
                } else {
                    status.set_state("listening");
                    eprintln!("listening: speak now");
                }
            } else if vad.speaking() {
                vad.force_end();
                c.send_audio_end()?;
                armed = false;
                transcribing = true;
                pre.clear();
                if task_running {
                    eprintln!("transcribing…");
                } else {
                    status.set_state("transcribing");
                    eprintln!("transcribing…");
                }
            } else if task_running {
                // Pause barge-in listening; the task keeps running.
                armed = false;
                pre.clear();
                status.set_state("paused");
                eprintln!("barge-in listening paused; press the talk shortcut to resume");
            } else {
                armed = false;
                pre.clear();
                status.set_state("paused");
                eprintln!("listening paused");
            }
        }

        // Microphone chunks -> VAD -> AudioIn frames. While a task runs the
        // mic stays armed so the user can talk over it (barge-in).
        loop {
            let chunk = if !mic.first.is_empty() {
                mic.first.remove(0)
            } else {
                match mic.rx.try_recv() {
                    Ok(c) => c,
                    Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                }
            };
            if !armed {
                continue;
            }
            let now_ms = started.elapsed().as_millis() as u64;
            match vad.push(&chunk, now_ms) {
                VadEvent::Silence => {
                    pre.push(chunk);
                    if pre.len() > audio::PRE_ROLL_CHUNKS {
                        pre.remove(0);
                    }
                }
                VadEvent::SpeechStart => {
                    for p in pre.drain(..) {
                        c.send_audio(&p)?;
                    }
                    c.send_audio(&chunk)?;
                    if task_running {
                        // Keep state "working"; partials fill status.partial.
                        eprintln!("hearing you… (barge-in)");
                    } else {
                        status.set_state("hearing");
                        eprintln!("hearing you…");
                    }
                }
                VadEvent::Speech => c.send_audio(&chunk)?,
                VadEvent::SpeechEnd => {
                    c.send_audio(&chunk)?;
                    c.send_audio_end()?;
                    armed = false;
                    transcribing = true;
                    pre.clear();
                    if task_running {
                        eprintln!("transcribing…");
                    } else {
                        status.set_state("transcribing");
                        eprintln!("transcribing…");
                    }
                }
            }
        }

        // Brain events: the end of a task arms the microphone again.
        match c.pump(Duration::from_millis(40))? {
            Some(BrainEvent::TaskUpdated(t)) => {
                let title = t.title.trim().to_string();
                let finished = matches!(t.state.as_str(), "done" | "stopped");
                let active = t.state == "active";
                if last_task.as_ref() != Some(&t.task_id) && !title.is_empty() && !finished {
                    last_task = Some(t.task_id.clone());
                    if let UiUpdate::Heard(announced) = status.task_title(&title) {
                        notify("Skydive 收到", &announced);
                        eprintln!("you said: {announced} ✓ received");
                    }
                }
                if active {
                    if current_task.as_ref() != Some(&t.task_id) || !task_running {
                        // A new task (possibly replacing one through barge-in):
                        // re-arm barge-in listening as usual.
                        current_task = Some(t.task_id.clone());
                        task_running = true;
                        transcribing = false;
                        if !c.stopped() {
                            armed = true;
                            pre.clear();
                            status.set_state("working");
                        }
                    }
                } else if finished && current_task.as_ref() == Some(&t.task_id) {
                    current_task = None;
                    task_running = false;
                    if transcribing {
                        // A barge-in utterance is still in flight: wait for
                        // its new task, error or stop before re-arming.
                    } else if !c.stopped() {
                        armed = true;
                        pre.clear();
                        if vad.speaking() {
                            status.set_state("hearing");
                        } else {
                            status.set_state("listening");
                            eprintln!("task {} — listening again", t.state);
                        }
                    }
                }
            }
            Some(BrainEvent::LiveTranscript(t)) => match t.role {
                LiveRole::User => match status.user_transcript(&t.text, t.is_final) {
                    UiUpdate::Partial(text) => eprintln!("… {text}"),
                    UiUpdate::Heard(text) => {
                        notify("Skydive 收到", &text);
                        eprintln!("you said: {text} ✓ received");
                    }
                    _ => {}
                },
                LiveRole::Agent => {
                    if let UiUpdate::Agent(text) = status.agent_transcript(&t.text, t.is_final) {
                        announce_agent(&text);
                    }
                }
            },
            Some(BrainEvent::Say(s)) => {
                if let UiUpdate::Agent(text) = status.say(&s.text) {
                    announce_agent(&text);
                }
            },
            Some(BrainEvent::Label(l)) => {
                // stop() always emits Paused (even if already Paused): that is
                // the stop-word response when no task is left to update.
                if l.label == "Paused" && transcribing {
                    transcribing = false;
                    if !task_running && !c.stopped() {
                        armed = true;
                        pre.clear();
                        status.set_state("listening");
                        eprintln!("stopped — listening again");
                    }
                }
            }
            Some(BrainEvent::Error(e)) => {
                eprintln!("brain error ({}): {}", e.code, e.message);
                status.error(&e.message);
                if transcribing && matches!(e.code.as_str(), "audio" | "bad_event") {
                    transcribing = false;
                    if !c.stopped() {
                        armed = true;
                        pre.clear();
                        if task_running {
                            // Noise during barge-in: the task keeps running.
                            status.set_state("working");
                            eprintln!("barge-in heard nothing; still working — listening again");
                        } else {
                            status.set_state("listening");
                            eprintln!("listening again");
                        }
                    }
                }
            }
            _ => {}
        }

        if last_frame.elapsed() >= Duration::from_secs(1) {
            c.capture_once()?;
            last_frame = Instant::now();
        }
    }

    for r in &c.results {
        out.push(format!("{} ok={} {}", r.cmd_id, r.ok, r.error.clone().unwrap_or_default()));
    }
    out.extend(c.said.iter().map(|s| format!("say: {s}")));
    if c.stopped() {
        out.push("stopped".into());
    }
    c.flush_voice_out();
    status.set_state("stopped");
    drop(mic);
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tts_voice_uses_mandarin_for_cjk_and_english_otherwise() {
        assert_eq!(tts_voice("It is the blue button"), "en");
        assert_eq!(tts_voice("点击蓝色按钮"), "cmn");
        assert_eq!(tts_voice("Open the 设置 app"), "cmn");
        assert_eq!(tts_voice("日本語"), "cmn"); // kanji are CJK ideographs
        assert_eq!(tts_voice("한국어"), "en"); // hangul is not Han
        assert_eq!(tts_voice("\u{20000}"), "cmn"); // Extension B
    }

    #[test]
    fn status_updates_partial_heard_and_dedupes_task_titles() {
        use std::sync::atomic::AtomicUsize;
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let dir = std::env::temp_dir().join(format!(
            "openskydive-status-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let home = dir.to_string_lossy().to_string();
        let read = || -> serde_json::Value {
            let text = std::fs::read_to_string(dir.join(".openskydive").join("voice-status.json")).unwrap();
            serde_json::from_str(&text).unwrap()
        };

        let mut s = Status::new(&home);
        s.flush();
        assert_eq!(read()["partial"], serde_json::Value::Null);

        // Partials update status.partial and are flushed on each change.
        assert_eq!(s.user_transcript("open", false), UiUpdate::Partial("open".into()));
        let doc = read();
        assert_eq!(doc["partial"], serde_json::json!("open"));
        assert_eq!(doc["heard"], serde_json::Value::Null);
        let seq = doc["seq"].as_u64().unwrap();
        assert_eq!(s.user_transcript("open", false), UiUpdate::None, "unchanged partial");
        assert_eq!(read()["seq"].as_u64().unwrap(), seq, "no write without a change");
        assert_eq!(
            s.user_transcript("open settings", false),
            UiUpdate::Partial("open settings".into())
        );
        assert_eq!(read()["partial"], serde_json::json!("open settings"));

        // The final transcript clears partial, sets heard and notifies.
        assert_eq!(
            s.user_transcript("open settings", true),
            UiUpdate::Heard("open settings".into())
        );
        let doc = read();
        assert_eq!(doc["partial"], serde_json::Value::Null);
        assert_eq!(doc["heard"], serde_json::json!("open settings"));
        assert_eq!(doc["seq"].as_u64().unwrap(), seq + 2);

        // TaskUpdated with the same title is deduped (no second notify/print).
        assert_eq!(s.task_title("open settings"), UiUpdate::None);
        assert_eq!(read()["seq"].as_u64().unwrap(), seq + 2);
        // A different title is announced and clears any leftover partial.
        assert_eq!(s.task_title("something else"), UiUpdate::Heard("something else".into()));
        assert_eq!(read()["heard"], serde_json::json!("something else"));

        // The same phrase spoken again via final still notifies, and its task
        // title is deduped again.
        assert_eq!(s.user_transcript("hello", false), UiUpdate::Partial("hello".into()));
        assert_eq!(s.user_transcript("hello", true), UiUpdate::Heard("hello".into()));
        assert_eq!(s.task_title("hello"), UiUpdate::None);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_keeps_working_state_during_barge_in_and_clears_partial_on_error() {
        use std::sync::atomic::AtomicUsize;
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let dir = std::env::temp_dir().join(format!(
            "openskydive-barge-status-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let home = dir.to_string_lossy().to_string();
        let read = || -> serde_json::Value {
            let text = std::fs::read_to_string(dir.join(".openskydive").join("voice-status.json")).unwrap();
            serde_json::from_str(&text).unwrap()
        };
        let mut s = Status::new(&home);
        s.set_state("working");
        assert_eq!(s.user_transcript("open the", false), UiUpdate::Partial("open the".into()));
        let doc = read();
        assert_eq!(doc["state"], serde_json::json!("working"));
        assert_eq!(doc["partial"], serde_json::json!("open the"));
        // A noise/audio error clears the partial but keeps working if a task runs.
        s.error("No speech heard");
        let doc = read();
        assert_eq!(doc["state"], serde_json::json!("working"));
        assert_eq!(doc["partial"], serde_json::Value::Null);
        assert_eq!(doc["error"], serde_json::json!("No speech heard"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn status_agent_transcripts_act_like_say_without_duplicating_it() {
        use std::sync::atomic::AtomicUsize;
        static NEXT: AtomicUsize = AtomicUsize::new(1);
        let dir = std::env::temp_dir().join(format!(
            "openskydive-agent-status-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::SeqCst)
        ));
        let home = dir.to_string_lossy().to_string();
        let mut s = Status::new(&home);

        // Cumulative agent transcript: only the new suffix is announced.
        assert_eq!(
            s.agent_transcript("Opening the", false),
            UiUpdate::Agent("Opening the".into())
        );
        assert_eq!(s.said.as_deref(), Some("Opening the"));
        assert_eq!(
            s.agent_transcript("Opening the search field", false),
            UiUpdate::Agent("search field".into())
        );
        assert_eq!(s.said.as_deref(), Some("Opening the search field"));
        assert_eq!(s.agent_transcript("Opening the search field", true), UiUpdate::None);
        // The Say event with the same text is not repeated.
        assert_eq!(s.say("Opening the search field"), UiUpdate::None);
        assert_eq!(s.said.as_deref(), Some("Opening the search field"));

        // A Say event first suppresses the matching transcript, but a new Say
        // or a different transcript is still announced.
        assert_eq!(s.say("Done."), UiUpdate::Agent("Done.".into()));
        assert_eq!(s.agent_transcript("Done.", true), UiUpdate::None);
        assert_eq!(s.agent_transcript("Done. Next step.", false), UiUpdate::Agent("Next step.".into()));
        assert_eq!(s.say("Done."), UiUpdate::Agent("Done.".into()));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
