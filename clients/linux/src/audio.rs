//! Microphone capture for voice mode.
//!
//! A child process (`arecord` through the PipeWire/Pulse ALSA plugin, else
//! `pw-record`) streams PCM16 LE, 24 kHz, mono to stdout. A reader thread cuts
//! it into 20 ms chunks; the voice loop runs the energy VAD below.

use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::thread;
use std::time::Duration;

/// 20 ms of PCM16 mono at 24 kHz.
pub const CHUNK_BYTES: usize = 960;
/// Speech threshold (dBFS) in one 20 ms window; speech is about -40..-15.
pub const SPEECH_DBFS: f32 = -40.0;
/// An utterance ends after this much audio with no speech window.
pub const END_SILENCE_MS: u64 = 650;
/// Hard cap on one recording, matching the brain's push-to-talk cap.
pub const MAX_UTTERANCE_MS: u64 = 120_000;
/// Chunks kept before speech is first detected (300 ms).
pub const PRE_ROLL_CHUNKS: usize = 15;
/// Consecutive speech windows that confirm speech (60 ms): a click or pop does
/// not start an utterance.
pub const SPEECH_CONFIRM_CHUNKS: usize = 3;

/// RMS level of one PCM16 LE chunk in dBFS (digital silence is about -120).
pub fn dbfs(chunk: &[u8]) -> f32 {
    let mut sum = 0.0f64;
    let mut n = 0usize;
    for s in chunk.chunks_exact(2) {
        let x = i16::from_le_bytes([s[0], s[1]]) as f64;
        sum += x * x;
        n += 1;
    }
    if n == 0 {
        return -120.0;
    }
    let rms = (sum / n as f64).sqrt() / 32768.0;
    (20.0 * rms.max(1e-9).log10()) as f32
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VadEvent {
    /// No speech yet (or speech ended).
    Silence,
    /// Speech just started: flush the pre-roll and this chunk.
    SpeechStart,
    /// Speech continues.
    Speech,
    /// End of silence after speech (or the cap was reached).
    SpeechEnd,
}

/// Energy voice-activity detector over 20 ms chunks and a monotonic clock.
#[derive(Debug)]
pub struct Vad {
    speaking: bool,
    last_voice_ms: u64,
    start_ms: u64,
    loud_run: usize,
}

impl Vad {
    pub fn new() -> Self {
        Vad {
            speaking: false,
            last_voice_ms: 0,
            start_ms: 0,
            loud_run: 0,
        }
    }

    pub fn speaking(&self) -> bool {
        self.speaking
    }

    /// Feed one 20 ms chunk; `now_ms` is a monotonic clock in milliseconds.
    pub fn push(&mut self, chunk: &[u8], now_ms: u64) -> VadEvent {
        let voice = dbfs(chunk) > SPEECH_DBFS;
        if !self.speaking {
            self.loud_run = if voice { self.loud_run + 1 } else { 0 };
            if self.loud_run >= SPEECH_CONFIRM_CHUNKS {
                self.speaking = true;
                self.start_ms = now_ms;
                self.last_voice_ms = now_ms;
                return VadEvent::SpeechStart;
            }
            return VadEvent::Silence;
        }
        if voice {
            self.last_voice_ms = now_ms;
        }
        if now_ms.saturating_sub(self.last_voice_ms) >= END_SILENCE_MS
            || now_ms.saturating_sub(self.start_ms) >= MAX_UTTERANCE_MS
        {
            self.speaking = false;
            return VadEvent::SpeechEnd;
        }
        VadEvent::Speech
    }

    /// Manual end (the talk shortcut pressed while speaking).
    pub fn force_end(&mut self) {
        self.speaking = false;
    }
}

/// The recorder child process; killed on drop.
pub struct Recorder {
    child: Child,
}

impl Drop for Recorder {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// A running microphone recorder: chunks arrive on `rx`.
pub struct Mic {
    pub rx: Receiver<Vec<u8>>,
    /// Chunks already received while proving the recorder works.
    pub first: Vec<Vec<u8>>,
    _child: Recorder,
}

fn spawn_program(prog: &str, args: &[&str]) -> Result<Mic, String> {
    let mut child = Command::new(prog)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| format!("{prog}: {e}"))?;
    let Some(mut stdout) = child.stdout.take() else {
        let _ = child.kill();
        return Err(format!("{prog}: no stdout"));
    };
    let (tx, rx) = channel::<Vec<u8>>();
    thread::Builder::new()
        .name("openskydive-mic".into())
        .spawn(move || {
            let mut buf = vec![0u8; CHUNK_BYTES];
            loop {
                if stdout.read_exact(&mut buf).is_err() {
                    break;
                }
                if tx.send(buf.clone()).is_err() {
                    break;
                }
            }
        })
        .map_err(|e| format!("mic thread: {e}"))?;
    // A recorder that starts but produces no audio (wrong device, busy mic)
    // must not be taken for a working microphone.
    match rx.recv_timeout(Duration::from_millis(2500)) {
        Ok(first) => Ok(Mic {
            rx,
            first: vec![first],
            _child: Recorder { child },
        }),
        Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => {
            let _ = child.kill();
            let _ = child.wait();
            Err(format!("{prog}: no audio within 2.5 s"))
        }
    }
}

/// Start the first recorder that works: arecord (PipeWire/Pulse ALSA plugin)
/// then pw-record.
pub fn start() -> Result<Mic, String> {
    let attempts: [(&str, &[&str]); 2] = [
        (
            "arecord",
            &["-q", "-D", "default", "-f", "S16_LE", "-r", "24000", "-c", "1", "-t", "raw"],
        ),
        (
            "pw-record",
            &["-q", "--rate", "24000", "--channels", "1", "--format", "s16", "-"],
        ),
    ];
    let mut last = String::new();
    for (prog, args) in attempts {
        match spawn_program(prog, args) {
            Ok(mic) => return Ok(mic),
            Err(e) => last = e,
        }
    }
    Err(format!("no working microphone recorder ({last})"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone(dbfs_target: f32) -> Vec<u8> {
        // Square wave at the amplitude that gives the requested RMS.
        let amp = 32768.0 * 10f32.powf(dbfs_target / 20.0);
        let a = amp.clamp(0.0, 32767.0) as i16;
        let mut out = Vec::with_capacity(CHUNK_BYTES);
        for i in 0..CHUNK_BYTES / 2 {
            let s = if i % 2 == 0 { a } else { -a };
            out.extend_from_slice(&s.to_le_bytes());
        }
        out
    }

    #[test]
    fn dbfs_of_silence_and_tone() {
        assert!(dbfs(&vec![0u8; CHUNK_BYTES]) < -100.0);
        let level = dbfs(&tone(-20.0));
        assert!((level - -20.0).abs() < 0.5, "{level}");
    }

    #[test]
    fn vad_finds_speech_and_its_end() {
        let mut vad = Vad::new();
        let quiet = tone(-70.0);
        let loud = tone(-20.0);
        assert_eq!(vad.push(&quiet, 0), VadEvent::Silence);
        // One or two loud windows are not enough: a click does not start speech.
        assert_eq!(vad.push(&loud, 20), VadEvent::Silence);
        assert_eq!(vad.push(&loud, 40), VadEvent::Silence);
        assert_eq!(vad.push(&loud, 60), VadEvent::SpeechStart);
        assert_eq!(vad.push(&loud, 80), VadEvent::Speech);
        assert_eq!(vad.push(&quiet, 100), VadEvent::Speech);
        // 650 ms of silence after the last speech window (80 ms) ends the utterance.
        assert_eq!(vad.push(&quiet, 720), VadEvent::Speech); // 640 ms
        assert_eq!(vad.push(&quiet, 740), VadEvent::SpeechEnd); // 660 ms
        assert!(!vad.speaking());
        assert_eq!(vad.push(&quiet, 760), VadEvent::Silence);
        // A short silence shorter than 650 ms stays inside the speech.
        let mut v2 = Vad::new();
        assert_eq!(v2.push(&loud, 0), VadEvent::Silence);
        assert_eq!(v2.push(&loud, 20), VadEvent::Silence);
        assert_eq!(v2.push(&loud, 40), VadEvent::SpeechStart);
        assert_eq!(v2.push(&quiet, 100), VadEvent::Speech);
        assert_eq!(v2.push(&quiet, 680), VadEvent::Speech); // 640 ms after 40 ms
        assert_eq!(v2.push(&quiet, 700), VadEvent::SpeechEnd); // 660 ms after 40 ms
    }

    #[test]
    fn vad_caps_a_never_ending_utterance() {
        let mut vad = Vad::new();
        let loud = tone(-20.0);
        assert_eq!(vad.push(&loud, 0), VadEvent::Silence);
        assert_eq!(vad.push(&loud, 20), VadEvent::Silence);
        assert_eq!(vad.push(&loud, 40), VadEvent::SpeechStart);
        let mut ended = false;
        for t in (60..=MAX_UTTERANCE_MS + 60).step_by(20) {
            if vad.push(&loud, t) == VadEvent::SpeechEnd {
                ended = true;
                break;
            }
        }
        assert!(ended);
    }
}
