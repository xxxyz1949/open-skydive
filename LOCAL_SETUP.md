# Local Linux setup (voice + screen agent on KDE Wayland)

This clone has local patches that turn Open Skydive into a push-to-talk /
continuous-listening voice agent driven by a global hotkey on KDE Wayland.

## Hotkeys

| Keys | What happens |
|---|---|
| **Ctrl+Space** | Start a voice session (no session running), or do nothing if one is already listening |
| **Ctrl+Esc** | Stop the session and everything it is doing |

Ctrl+Space is held by the `skydive-hotkey` user service (XDG GlobalShortcuts
portal, app id `ai.openskydive.App`). In a running session it writes to
`~/.openskydive/talk.fifo` to pause/resume listening (or end the utterance
early while speaking). The client keeps listening: speech is detected by an
energy VAD, streamed to the brain as AudioIn frames and transcribed locally
(parakeet:v3). After each task the microphone is armed again automatically;
say "stop" to stop a task or press Ctrl+Esc to end the session.

The client mirrors every event into `~/.openskydive/voice-status.json`
(seq, state, heard, said, error). The OpenCode TUI plugin
`~/.config/opencode/plugins/skydive-tui/tui.js` (listed in `cli.json`
`plugins`) polls it and shows toasts: what you said (`✓ 收到: ...`), the
agent's spoken answer (`Skydive: ...`), errors and "正在听…".
`say` lines are also read aloud with espeak-ng (fallback spd-say).

## Pieces

- `openskydive-brain.service` (systemd --user): `openskydive serve` on
  ws://127.0.0.1:8765 with `~/.config/openskydive/config.toml`:
  `provider = "deepseek:deepseek-flash"` (DeepSeek API, vision-capable, ~0.5 s TTFT; key in `~/.config/openskydive/env` as DEEPSEEK_API_KEY, loaded by the unit EnvironmentFile). `chatgpt:` (Codex CLI) remains available as a drop-in alternative,
  `decider = "local"`, `stt = "parakeet:v3"`.
  Run logs: `~/open-skydive/runs/` (JSONL).
- `openskydive-hotkey.service` (systemd --user): `~/.local/bin/skydive-hotkey`
  runs in `app-openskydive-hotkey.scope`, registers app id
  `ai.openskydive.App` with `org.freedesktop.host.portal.Registry.Register`
  (required by xdg-desktop-portal >= 1.21) and binds Ctrl+Space through
  GlobalShortcuts. Log: `~/.openskydive/hotkey.log`.
- `~/.local/bin/skydive-start`: starts the brain if needed, then runs
  `openskydive-linux --voice --mode drive --consent-drive --auto-approve`.
  With arguments it runs a text task instead, e.g.
  `skydive-start --text "open settings" --mode dry-run`.
- `~/.local/bin/skydive-stop`: kills the client session (brain stays for MCP).
- OpenCode MCP `openskydive` in `~/.config/opencode/opencode.json`: the 17
  `openskydive_*` tools talk to the running brain/session (`openskydive mcp`).

## Local patches (clients/)

- `core/src/runner.rs`: new flags `--consent-drive` (required for
  `--mode drive`), `--auto-approve` (approves every confirmation), `--voice`.
- `core/src/session.rs`: `Client::send_audio` (AudioIn media frames) and
  `send_audio_end` (`input.audio.end`).
- `linux/src/audio.rs`: microphone recorder (arecord, else pw-record) at
  24 kHz mono PCM16, energy VAD (`SPEECH_DBFS = -40`, 3 confirmation windows,
  900 ms end silence, 120 s cap, 300 ms pre-roll).
- `linux/src/voice.rs`: voice loop (listen -> stream -> `input.audio.end` ->
  STT/plan/act -> re-arm; prints agent `say` lines; pid file
  `~/.openskydive/client.pid`).
- `linux/src/monitor.rs`: stop shortcut preferred trigger `CTRL+Escape`
  (XDG shortcuts spec syntax), Talk signal plumbing.
- `linux/src/portal_dbus.rs`: `Portal::connect` registers app id
  `ai.openskydive.App` (best effort) before any portal call.

## Notes

- Desktop entry `~/.local/share/applications/ai.openskydive.App.desktop`
  backs the app id.
- KDE GlobalShortcuts: `preferred_trigger` is only a default. If an action
  already exists in kglobalshortcutsrc with no keys, KDE does not prompt
  again; bind with `KGlobalAccel.setShortcut` (flags=4 NoAutoloading) or the
  System Settings shortcuts page.
- Build: `cargo build --release --locked --manifest-path clients/Cargo.toml
  -p openskydive-linux --features pipewire` (needs pipewire-devel, clang).
- Tests: `cargo test --locked --manifest-path clients/Cargo.toml
  -p openskydive-client-core --lib` and `-p openskydive-linux --lib
  --features pipewire`.

## Streaming, Guide drawing, voice HUD (Skydive parity)

- Streaming transcripts: the brain emits `live.transcript` `{role, text, final}`
  while you speak (local parakeet, ~1 s partials). The client mirrors the
  partial text to `voice-status.json` field `partial` and announces the final
  transcript once (`heard`). The chatgpt: planner now streams text deltas, so
  each complete command line executes immediately.
- `voice_out` (media kind 3, PCM16 24 kHz mono): decoded in `clients/core`
  and played by `clients/linux/src/player.rs` (pw-play → paplay → aplay).
- Guide-mode drawing: the client advertises the `draw` capability;
  draw commands (circle, arrow, highlight, box, label, step, card, text, pen,
  marker, erase, clear, answer, `@id`, `#N` element refs) are rendered by the
  transparent click-through GTK4 helper `~/.openskydive/draw-overlay.py`
  driven by `~/.openskydive/draw.json`; each draw acks `observed.via=overlay`
  and never posts input.
- Voice HUD: `~/.local/bin/skydive-hud` (Gtk4/Adw, official Ferris art from
  `~/.local/share/openskydive/hud/`, `SKYDIVE_HUD_MASCOT=gopher` switches to
  the Go gopher) runs as `openskydive-hud.service`, polls voice-status.json
  and shows state, `你: ...`, `Skydive: ...` and a stop button.
- TTS: `say` lines are spoken with espeak-ng (`-v cmn` for CJK text, `-v en`
  otherwise), fallback spd-say. Desktop notifications via notify-send.
- Fork with these patches: https://github.com/xxxyz1949/open-skydive
  (`~/.local/bin/skydive-push` commits and pushes to it).
