//! Voice mode for the Linux client.
//!
//! The launcher starts the session; the microphone is armed right away.
//! Speech is detected by an energy VAD (`audio::Vad`), streamed to the brain
//! as AudioIn frames, and `input.audio.end` ends the utterance. The brain
//! transcribes locally, plans and drives the task; when the task finishes the
//! microphone is armed again, so the session keeps listening until Ctrl+Esc
//! (the stop shortcut) stops it all. The talk shortcut pauses/resumes
//! listening, or ends the utterance early while speaking.

use std::sync::atomic::Ordering;
use std::sync::mpsc::TryRecvError;
use std::time::{Duration, Instant};

use openskydive_client_core::privacy::CaptureScope;
use openskydive_client_core::protocol::BrainEvent;
use openskydive_client_core::runner::{Args, FAKE_TARGET};
use openskydive_client_core::safety::ConfirmPolicy;
use openskydive_client_core::session::{Client, ClientConfig};
use openskydive_client_core::transport::WsTransport;

use crate::audio::{self, Vad, VadEvent};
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

pub fn run(a: &Args) -> Result<Vec<String>, String> {
    let _pid_guard = {
        let home = std::env::var("HOME").unwrap_or_else(|_| "/".into());
        let path = std::path::PathBuf::from(home).join(".openskydive").join("client.pid");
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
    c.set_user_monitor(user_monitor(monitor));
    let created = c.start(Duration::from_secs(5))?;
    let mut out = vec![format!("session {} with {}", created.session, created.brain)];
    c.capture_once()?;

    let mut mic = audio::start()?;
    let mut vad = Vad::new();
    let started = Instant::now();
    let mut pre: Vec<Vec<u8>> = Vec::new();
    let mut armed = true; // the launcher started this session to listen
    let mut busy = false; // transcription or task in flight
    let mut seen_talk = talk.load(Ordering::SeqCst);
    let mut last_frame = Instant::now();

    eprintln!(
        "voice mode: speak now — the talk shortcut pauses/resumes listening or ends an utterance; Ctrl+Esc stops everything"
    );

    loop {
        if c.stopped() {
            break;
        }

        // Talk shortcut presses since the last iteration (drained by poll_user/pump).
        let n = talk.load(Ordering::SeqCst);
        if n != seen_talk {
            seen_talk = n;
            if busy {
                eprintln!("a task is running; Ctrl+Esc stops it");
            } else if !armed {
                armed = true;
                pre.clear();
                eprintln!("listening: speak now");
            } else if vad.speaking() {
                vad.force_end();
                c.send_audio_end()?;
                armed = false;
                busy = true;
                pre.clear();
                eprintln!("transcribing…");
            } else {
                armed = false;
                pre.clear();
                eprintln!("listening paused");
            }
        }

        // Microphone chunks -> VAD -> AudioIn frames.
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
                    eprintln!("hearing you…");
                }
                VadEvent::Speech => c.send_audio(&chunk)?,
                VadEvent::SpeechEnd => {
                    c.send_audio(&chunk)?;
                    c.send_audio_end()?;
                    armed = false;
                    busy = true;
                    pre.clear();
                    eprintln!("transcribing…");
                }
            }
        }

        // Brain events: the end of a task arms the microphone again.
        match c.pump(Duration::from_millis(40))? {
            Some(BrainEvent::TaskUpdated(t)) if matches!(t.state.as_str(), "done" | "stopped") => {
                if busy {
                    busy = false;
                    if !c.stopped() {
                        armed = true;
                        pre.clear();
                        eprintln!("task {} — listening again", t.state);
                    }
                }
            }
            Some(BrainEvent::Say(s)) => {
                eprintln!("skydive: {}", s.text);
            }
            Some(BrainEvent::Error(e)) => {
                eprintln!("brain error ({}): {}", e.code, e.message);
                if busy {
                    busy = false;
                    if !c.stopped() {
                        armed = true;
                        pre.clear();
                        eprintln!("listening again");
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
    drop(mic);
    Ok(out)
}
