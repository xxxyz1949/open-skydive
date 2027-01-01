//! Agent voice playback for voice mode.
//!
//! The brain sends `voice_out` binary frames: PCM16 LE, 24 kHz, mono (media
//! kind 3). A child process plays the stream from stdin (`pw-play`, else
//! `paplay`, else `aplay`); a writer thread feeds it so the voice loop never
//! blocks on the audio pipe. If the player exits it is restarted on the next
//! frame, and `flush` (stop, interruption, session end) kills it so queued
//! audio is dropped; the next frame starts a fresh process.

use std::io::Write;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, SyncSender, TrySendError, sync_channel};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};

use openskydive_client_core::session::VoiceOutSink;

/// Playback programs in fallback order; every one reads raw PCM from stdin.
pub const PLAYERS: [(&str, &[&str]); 3] = [
    ("pw-play", &["--rate", "24000", "--channels", "1", "--format", "s16", "-"]),
    (
        "paplay",
        &["--raw", "--rate=24000", "--channels=1", "--format=s16le"],
    ),
    ("aplay", &["-q", "-f", "S16_LE", "-r", "24000", "-c", "1", "-t", "raw"]),
];

/// Frames buffered before dropping new audio rather than blocking the loop.
const QUEUE_FRAMES: usize = 256;

fn spawn_player() -> Option<(ChildStdin, Child)> {
    for (prog, args) in PLAYERS {
        let mut child = match Command::new(prog)
            .args(args)
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
        {
            Ok(c) => c,
            Err(_) => continue,
        };
        let Some(stdin) = child.stdin.take() else {
            let _ = child.kill();
            let _ = child.wait();
            continue;
        };
        // A player that exits at once (no audio server/device) falls through
        // to the next candidate instead of eating every frame.
        if let Ok(Some(_)) = child.try_wait() {
            continue;
        }
        return Some((stdin, child));
    }
    None
}

fn writer_loop(
    rx: Receiver<Vec<u8>>,
    mut stdin: ChildStdin,
    child: Arc<Mutex<Option<Child>>>,
    alive: Arc<AtomicBool>,
) {
    while let Ok(pcm) = rx.recv() {
        if stdin.write_all(&pcm).is_err() || stdin.flush().is_err() {
            break; // the player died: the next play() restarts it
        }
        let exited = match child.lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(c) => matches!(c.try_wait(), Ok(Some(_))),
                None => true,
            },
            Err(_) => true,
        };
        if exited {
            break;
        }
    }
    alive.store(false, Ordering::SeqCst);
    if let Ok(mut guard) = child.lock()
        && let Some(mut c) = guard.take()
    {
        let _ = c.kill();
        let _ = c.wait();
    }
}

struct Active {
    tx: SyncSender<Vec<u8>>,
    child: Arc<Mutex<Option<Child>>>,
    alive: Arc<AtomicBool>,
    thread: JoinHandle<()>,
}

/// Plays inbound `voice_out` PCM frames; spawns the player lazily.
pub struct AudioPlayer {
    active: Option<Active>,
}

impl AudioPlayer {
    pub fn new() -> Self {
        AudioPlayer { active: None }
    }

    fn is_alive(&self) -> bool {
        let Some(active) = &self.active else {
            return false;
        };
        if !active.alive.load(Ordering::SeqCst) {
            return false;
        }
        match active.child.lock() {
            Ok(mut guard) => match guard.as_mut() {
                Some(c) => matches!(c.try_wait(), Ok(None)),
                None => false,
            },
            Err(_) => false,
        }
    }

    fn start(&mut self) -> bool {
        let Some((stdin, child)) = spawn_player() else {
            return false;
        };
        let child = Arc::new(Mutex::new(Some(child)));
        let alive = Arc::new(AtomicBool::new(true));
        let (tx, rx) = sync_channel::<Vec<u8>>(QUEUE_FRAMES);
        let thread_child = child.clone();
        let thread_alive = alive.clone();
        match thread::Builder::new()
            .name("openskydive-player".into())
            .spawn(move || writer_loop(rx, stdin, thread_child, thread_alive))
        {
            Ok(thread) => {
                self.active = Some(Active {
                    tx,
                    child,
                    alive,
                    thread,
                });
                true
            }
            Err(_) => {
                if let Ok(mut guard) = child.lock()
                    && let Some(mut c) = guard.take()
                {
                    let _ = c.kill();
                    let _ = c.wait();
                }
                false
            }
        }
    }

    fn stop_active(&mut self) {
        if let Some(active) = self.active.take() {
            if let Ok(mut guard) = active.child.lock()
                && let Some(mut c) = guard.take()
            {
                let _ = c.kill();
                let _ = c.wait();
            }
            active.alive.store(false, Ordering::SeqCst);
            drop(active.tx);
            let _ = active.thread.join();
        }
    }

    /// Queue one PCM16 LE 24 kHz mono chunk for playback. Restarts the player
    /// if it died; never blocks the session loop.
    pub fn play(&mut self, pcm: &[u8]) {
        if pcm.is_empty() {
            return;
        }
        if !self.is_alive() {
            self.stop_active();
            if !self.start() {
                return;
            }
        }
        let disconnected = match self.active.as_ref() {
            Some(active) => match active.tx.try_send(pcm.to_vec()) {
                Ok(()) => return,
                // The player is behind: drop this chunk instead of stalling the session.
                Err(TrySendError::Full(_)) => return,
                Err(TrySendError::Disconnected(_)) => true,
            },
            None => true,
        };
        if disconnected {
            self.stop_active();
            if self.start()
                && let Some(active) = self.active.as_ref()
            {
                let _ = active.tx.try_send(pcm.to_vec());
            }
        }
    }

    /// Kill the current player and drop queued audio (stop/NACK/session end).
    /// The next `play` starts a new player.
    pub fn flush(&mut self) {
        self.stop_active();
    }
}

impl Drop for AudioPlayer {
    fn drop(&mut self) {
        self.stop_active();
    }
}

impl VoiceOutSink for AudioPlayer {
    fn play(&mut self, pcm: &[u8]) {
        AudioPlayer::play(self, pcm);
    }
    fn flush(&mut self) {
        AudioPlayer::flush(self);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn player_commands_play_pcm16_24k_mono_from_stdin() {
        let names: Vec<&str> = PLAYERS.iter().map(|(p, _)| *p).collect();
        assert_eq!(names, ["pw-play", "paplay", "aplay"]);
        let args: Vec<String> = PLAYERS
            .iter()
            .flat_map(|(p, a)| a.iter().map(move |x| format!("{p} {x}")))
            .collect();
        assert!(args.iter().any(|a| a.contains("24000")));
        assert!(args.iter().any(|a| a.contains("channels") || a.contains("-c")));
        assert!(args.iter().any(|a| a == "pw-play -"), "{args:?}");
    }

    #[test]
    fn empty_play_and_flush_never_spawn_a_player() {
        let mut p = AudioPlayer::new();
        p.play(&[]);
        p.flush();
        assert!(p.active.is_none());
        assert!(!p.is_alive());
    }
}
