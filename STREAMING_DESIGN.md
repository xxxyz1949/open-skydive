# OpenAI Skydive streaming / full-duplex design → OpenSkydive (Linux, keyless)

Updated: 2027-01-01. Scope: brain-side protocol/audio/planner changes in this repo;
client (Rust) changes are listed as remaining work and were not made here.

Evidence method: this note follows the REA evidence rules in
[morluto/rea `docs/rea-guide.md`](https://github.com/morluto/rea/blob/main/docs/rea-guide.md)
("How REA records evidence"): conclusions cite the specific source and section,
observed artifacts are kept separate from inference, and unanswered questions
are listed as residual unknowns. The Skydive client binary was **not** present
on this Linux host; every Skydive claim below comes from the published
reverse-engineering reports (secondary evidence), and is labelled as what those
reports observed vs what they inferred.

## Source key and evidence tags

| Tag | Source |
|---|---|
| **AEZ §n** | [aezizhu/skydive-reverse-engineering](https://github.com/aezizhu/skydive-reverse-engineering), [`docs/ANALYSIS.md`](https://github.com/aezizhu/skydive-reverse-engineering/blob/main/docs/ANALYSIS.md) §n (static analysis of `Skydive.app` 26.1213.1002518) |
| **AEZ README** | same repo, `README.md` "Highlights of the Design" |
| **TONY §n** | [tony-sha/opendive](https://github.com/tony-sha/opendive), [`docs/REVERSE_ENGINEERING.md`](https://github.com/tony-sha/opendive/blob/main/docs/REVERSE_ENGINEERING.md) §n (static analysis incl. `@oai/sky`/`SkyNative`) |
| **RES README** | [leezhuuuuu/Skydive-Research](https://github.com/leezhuuuuu/Skydive-Research), `README.md` TL;DR (items 1–7) |
| **RES-MEDIA §n** | same repo, [`docs/02-architecture/media-and-transport.md`](https://github.com/leezhuuuuu/Skydive-Research/blob/main/docs/02-architecture/media-and-transport.md) §n |
| **RES-INPUT §n** | same repo, [`docs/02-architecture/input-rendering-and-state.md`](https://github.com/leezhuuuuu/Skydive-Research/blob/main/docs/02-architecture/input-rendering-and-state.md) §n |
| **VALEN** | [Valen Team, "Full-duplex interaction in Skydive"](https://valen-team.github.io/blog/open-skydive-duplex/) (2026-12-16; old `/blogs/open-skydive-duplex` redirects here) |
| **WEN §n** | [wenfengwang/opendive](https://github.com/wenfengwang/opendive), [`docs/research/skydive-media-path.md`](https://github.com/wenfengwang/opendive/blob/main/docs/research/skydive-media-path.md) §n (incl. "Corrections" and "What remains unknown") |

Evidence classes used inline:

- **[Observed]** = static artifact/string/metadata or client-behaviour finding
  reported by the cited RE source (`Skydive` app types/strings, `skydive_v1`
  decoder types, telemetry names). "Observed in RE notes" is not a packet
  capture and not independently re-verified on this host.
- **[Documented]** = OpenAI/Help/launch statement quoted by a cited source.
- **[Inferred]** = the RE source's (or our) reasoning from observed names/shape;
  not directly established.
- **[OpenSkydive]** = fact about this repository, verified in local source/tests.

---

## 1. Skydive streaming mechanics (what the sources establish)

### 1.1 Continuous media uplink (audio + video) and the DataChannel

| Mechanic | What the sources say | Evidence |
|---|---|---|
| Transport | One persistent WebRTC session (`LiveKitWebRTC`, official libwebrtc) to `/realtime/sd`; Opus audio track + H.264 Annex-B video track + JSON DataChannel `SkydiveEvents/1` / `skydive_v1`; no LiveKit Room/signaling SDK strings. | [Observed] AEZ §4.1; TONY §4; WEN §3 |
| Video | Continuous desktop capture (`ScreenCaptureKit`), VideoToolbox low-latency H.264 in the app; configurable FPS (fixed or match display up to cap), default unknown. Client composes one video stream: active display large + thumbnail strip. | [Observed] AEZ §6.1; RES-MEDIA §5; WEN §1–2 |
| Video stream is continuous during actions | Official wording: "live video feed of the entire desktop … including while actions are running"; confirmed by client capture/encoder structure. | [Documented] WEN §"What OpenAI says"; TONY §4 [Observed] |
| Audio | Microphone (plus optional/system audio mix) as 48 kHz stereo PCM in 10 ms buffers → Opus. Custom audio device bypasses `VoiceProcessingIO`; playout path is empty (Skydive v1 does not play model speech). No client-side speech detection gates the uplink; local FFT meter only animates the orb. | [Observed] AEZ §6.2; RES-MEDIA §2; WEN §1–2 |
| Audio/video scheduling | Audio and video have independent schedules. Video uses capture cadence / frame interval; frames accumulate when capture outpaces the model queue, so the relevant latency is frame-capture → action, not capture FPS. | [Observed] VALEN "Concurrent media and action streams"; RES README item 2 [Inferred from telemetry names] |
| Fresh-frame injection / staleness | Telemetry names (`polling_for_input_frame_ms`, enqueue/inject times) suggest the engine receives each frame, queues it, and injects the newest at the next decode boundary, skipping backlogged old frames. | [Inferred] WEN §5; RES README item 2 |
| Frame atomic metadata | Two independent H.264 Annex-B SEI NALAUs are prepended per frame: Timing SEI (NTP capture timestamp, monotonic submit µs, display time µs) and View SEI (active view index, cursor display, desktop point x/y). Gateway must scan every NALU in the AU. | [Observed] RES-MEDIA §4; WEN §6 |
| Text header per step | Frame header template includes `Date`, `Time`, `Monotonic time`, `Frame time`, `Round-trip time`, `Held modifiers`, `Confirmed commands`; typed text and action results wait for the next picture. | [Observed] WEN §5 (template strings) |
| Input ordering | Text/action results and attached audio get receipts placing them at a token position in context; server can be told `{"type":"audio_clear"}` to drop buffered audio. | [Observed] AEZ §4.1; WEN §6 |
| Low-latency transport tuning | Six public Chromium field trials (DTLS1.3, SCTP snap, ICE+DTLS handshake, screenshare BWE probing, pacer pad-in-silence, min packet size 0), 2 Mbps initial BWE, 20 ms non-trickle ICE, VideoToolbox warmup, 0-RTT reservation reused when valid. | [Observed] RES-MEDIA §3; VALEN "Connection setup" |
| Barge-in audio semantics | Clearing the audio buffer discards pending audio; a 30 s unconsumed-audio watchdog exists. | [Observed] RES-MEDIA §2; VALEN "From readiness to click delivery" |

### 1.2 Streaming line-oriented command DSL and incremental updates

| Mechanic | What the sources say | Evidence |
|---|---|---|
| Line-oriented DSL | Model emits terse text commands, one per line, in **picture-pixel coordinates** (`move X,Y [SPEED]`, `click`, `drag`, `scroll`, `press`, `hotkey`, `text`, `release`, `sleep`, `wait`, `confirm`, `inspect`, ink/draw/task/symbolic commands). `release` clears held keys/mouse. | [Observed] AEZ §5; TONY §5; RES-INPUT §3.1 |
| Two parsing locations | On the `skydive_v1` Transceiver path the **server** parses model text and sends structured `computer.commands` updates; a local streaming parser (`streaming_parser`, `tokenCommand`) also exists in the client, probably for other backends (`DRIVER`/legacy). | [Observed] WEN "Actions" + "Corrections"; AEZ §4.2 [Observed event/field names] |
| Phased update shape | Each `SkydiveAppEvent.Update` has `op` ∈ `begin / delta / ready / cancelled`, `id`, `input_video_capture_ntp_ms` (optional in update), `command {body, kind, …}`, optional `preview {at, style}`. Typing and ink start on `delta`; clicks and keys run on `ready` (LiveTyping / InkPreview). | [Observed] WEN §7; VALEN "Incremental actions and source frames" |
| Single active streaming action | Only one LiveTyping session at a time (`begin` → `delta` append → `ready`), tracks `sentBytes` and `interrupted`; other commands cannot interleave during typing. Ink/label deltas append to canvas; `cancelled` removes/undoes. | [Observed] RES-INPUT §3.2; VALEN "Incremental actions" |
| Actions vs writes queues | Two isolated queues: `actions` strictly ordered by increasing `batch_seq` (input/draw), `writes` async (task/VFS/attachment SQLite) so persistence never blocks realtime interaction. | [Observed] RES-INPUT §3.2; RES-MEDIA §5 |
| Execution while model generates | Official/RE claim: commands execute as lines complete while model still generating; actions tied to the frame they were based on. | [Observed/Documented] TONY §4–5; WEN §7; VALEN "Acting on a stable instruction prefix" |

### 1.3 Frame freshness, staleness and instruction-revision guards

| Guard | Description | Evidence |
|---|---|---|
| Source frame timestamp | Commands carry `input_video_capture_ntp_ms`; frame telemetry carries the capture time. Using arrival time instead of capture time would miss layout changes during transit (example: 300 ms). | [Observed] WEN §6–7; VALEN "Incremental actions and source frames" |
| Position check | Client keeps recent frames + `displayGeneration`; after approval re-checks the target against the fresh frame; commands based on stale context are skipped (`Skipped Skydive command: stale input context.`). Pointer/display changes require a fresh picture. | [Observed] WEN §7; VALEN "Two checks before execution"; RES-INPUT §2.3 |
| Instruction revision | Session and reply both carry `steeringRevision`; an update is checked against the current instruction. A changed request (e.g. "export" → "highlight") invalidates earlier actions even with no pixel change. | [Observed] VALEN "Two checks before execution" |
| `elapsed_credit` / staleness / NACK | Freshness guards use `stale_context`; wait/sleep can use `elapsed_credit`; in-flight commands older than the user interruption boundary report `skipped / stale_context`. | [Observed] RES README item 5; RES-INPUT §2.3 |
| Quiet periods | Text/pointer/keyboard/click quiet periods after user input; click countdown / review gate before risky actions. | [Observed] AEZ §5; WEN §7 |

### 1.4 Interruption, barge-in and physical input takeover

| Mechanic | Description | Evidence |
|---|---|---|
| User input wins | Physical mouse move / typing immediately pauses/yields agent input; agent releases only keys/buttons it holds (not user's modifiers); current reply's rest is skipped and a NACK is sent; Esc twice within 1 s kills task and releases held inputs. | [Observed/Documented] AEZ §6.2; TONY §6; WEN §7; RES-INPUT §2.3 |
| NACK scopes | `computer.input.nack` carries reason classes `escape`, `mouse_override`, `stale_context`, `safety_denied` (TONY §4) / OpenSkydive uses `user-input | escape | permission` (protocol v1); all held keys/buttons released. | [Observed] TONY §4; [OpenSkydive] `protocol/openskydive-protocol.v1.json` `InputNack` |
| Cancel semantics depend on progress | Clearing audio buffer drops pending audio; cancelling a queued action prevents later input; undoing a click already handled by the app needs an app-level undo. | [Inferred from observed fields] VALEN "From readiness to click delivery" |
| Focus / input capture | Main path uses no AX tree. Human keyboard input is captured by global `CGEventTap` and routed to the inactive launcher while OS focus stays on target app; falls back to borrowed focus when Secure Input is active. | [Observed] RES README item 6; RES-INPUT §1 |
| Server barge-in | Live model can speak during user speech; `audio_clear` drops buffered audio; telemetry counts `bidi_user_stop_count`. v1 Skydive does not speak replies (Uberti "it's a v1"); separate "bidi voice" telemetry suggests an optional second voice service. | [Observed] AEZ §6.2; WEN "Voice: two paths" + §7; [Inferred] role of bidi voice |

### 1.5 Early execution of stable instruction prefixes (Valen's Open Skydive experiment)

Valen's own open-source clone (not Skydive itself) measured a concrete
keyless-friendly approach: small VAD blocks (10 ms) with 400–500 ms endpoint
silence; a speech controller identifies clauses eligible for early execution
(e.g. "then click" supplies a separator and next action type). If the prior
clause specifies a supported action and has stayed stable ≥ 140 ms, it enters
review before speech end; the last clause waits for the endpoint so it can be
revised. A revision can replace the pending second step while preserving the
first. After approval, the target is re-checked on a fresh frame before click.
Evidence: [Observed in Valen's repo/replay] VALEN "Audio block size and endpoint
detection" and "Acting on a stable instruction prefix".

---

## 2. Mapping to OpenSkydive's protocol / brain / live modules

### 2.1 Wire protocol (`protocol/openskydive-protocol.v1.json`)

| Direction | Event / media | Status in OpenSkydive |
|---|---|---|
| client→brain | binary kind 1 JPEG frame, kind 2 PCM16 24 kHz mono audio, kind 4 live reference JPEG | exists |
| brain→client | binary kind 3 PCM16 24 kHz mono `voice_out` | exists in protocol + `Session.emit_media(3, ...)`; emitted by `LiveAgent` for backend `audio_out`; Rust core `pump()` currently discards all binary frames (`clients/core/src/session.rs` line ~292) |
| both | `live.start` / `live.stop`; brain `live.state` (`on`, `provider`, `fps`, `audio_rate`, `reference_window`, `error`) | exists |
| brain→client | `live.transcript` `{role: "user"|"agent", text, final}` | exists; before this change emitted only by LiveAgent; now also emitted for push-to-talk partials/final |
| brain→client | `live.activity` `{who, active, interrupted}` | exists; LiveAgent only |
| client→brain | `input.text.append`, `input.audio.end` | exists (push-to-talk: audio buffered until end) |
| brain→client | `computer.commands` (array of complete `WireCommand`: `cmd_id`, `line`, `seq`, `frame_seq`, `mode`, `target`, `element`, `image`) | exists; **no** `begin/delta/ready/cancelled` ops, no per-line preview/partial update, no capture timestamp beyond `frame_seq` |
| client→brain | `computer.command.results`, `computer.input.nack` (`scope`: user-input/escape/permission, `cmd_ids`, `released`) | exists |
| brain→client | `computer.safety.started/finished`, `confirm.request`, `confirm.reply`, `say`, `ink.draw`, `task.updated`, `clock.report`, `error` | exists |

Gaps vs Skydive event model: OpenSkydive `computer.commands` delivers only
completed lines; there is no incremental `begin/delta/ready/cancelled` stream,
no `steeringRevision`/`displayGeneration`, no explicit frame-capture NTP field
on commands (frame ring timestamp + seq only), and no `audio_clear` command
(brain simply clears its buffer on stop/live start).

### 2.2 Brain session (`src/openskydive/server/session.py`)

- **Before this change:** kind 2 audio extended `self.audio`; `input.audio.end`
  ran one final `listen()` (local parakeet batch STT via `make_stt(...).transcribe`)
  and only then started a planner task. No partial transcript existed on the
  server push-to-talk path. Live mode (`live.start`) forwarded kind 2 audio to
  `LiveAgent`, which has transcripts/activity/audio_out/tools/barge-in — but
  requires a cloud provider key and is refused when `voice_stays_local(cfg)`
  is true unless provider is `fake`.
- **After this change:** local push-to-talk emits `live.transcript` partials
  every `partial_every_s` (default 1.0 s) while the user speaks, and a final
  `live.transcript(final=True)` from `input.audio.end`; details in §3.
- `live_start()` uses `cfg.live_provider` or provider in `live.start`,
  constructs resolver (AX → decider choice → grounder), `LiveAgent`, and emits
  `live.state`. `voice_stays_local` blocks non-fake live providers.
- `stop()` cancels `self.transcription` and `self.job`; now also cancels partial
  STT; `computer.input.nack` calls `stop()` and for `scope="escape"` also
  `live_stop()`.

### 2.3 Live backend layer (`src/openskydive/live/`)

| File | Role / requirements |
|---|---|
| `base.py` | `LiveBackend` protocol: `connect`, `send_audio`, `send_frame`, `send_text`, `send_tool_result`, `events()` async stream of `LiveEvent` (`transcript_in/out`, `audio_out`, `tool_call/cancel`, `interrupted`, `activity`, `turn_complete`, `usage`, `error`, `closed`). |
| `agent.py` | Always-on loop: audio queue → backend; change-gated frames (fast when speaking/acting, 3 s idle; optional crops/reference); events → `live.transcript`, `live.activity`, `emit_media(3, audio_out)`, tools (`act/find/check/say/draw/task`) routed through `Session.live_act` (safety gate/modes). |
| `fake.py` | **Only keyless local backend**: energy VAD over audio, emits `(utterance N)` transcript after `silence_ms`, executes a scripted fixture (`click @"search field"`, …) through tools. `fake:fixture` is for tests/benches; it does not recognize speech or plan. Exempt from local-voice live refusal. |
| `gemini.py` | Gemini Live WebSocket via `providers/gemini_live.py`; requires `GEMINI_API_KEY`/`GOOGLE_API_KEY`; 1 fps native video + native audio, input/output transcription, tool calls, barge-in. |
| `openai.py` | OpenAI Realtime WebSocket; requires API key; server VAD, 24 kHz audio, image items/crops, tools, optional speech; `speak=False` default. |
| `qwen.py` | DashScope Omni realtime (OpenAI Realtime-like); requires `DASHSCOPE_API_KEY`; images via `input_image_buffer.append`; experimental. |
| `resolve.py` | Grounder/AX resolver for Live tool `@"target"`; `ProviderGrounder` needs a vision provider (cloud or local `openai-compatible:`/LM Studio); otherwise AX only. |

Selection: `cfg.live_provider` (default `gemini-live:gemini-4-live`) or
`provider` field in client `live.start`. CLI `serve` has no `--live-provider`
flag; `bench live` has `--live-provider`. There is **no real keyless live
backend** for speech + planning; `fake:*` is a scripted test backend, so it is
documented below but not wired as the service default.

### 2.4 Planner loop and providers (`brain/loop.py`, `providers/chatgpt.py`)

- **Loop already streams:** `Brain._turn` iterates `provider.stream(...)`;
  when a chunk contains `\n`, `LineParser.feed(chunk)` returns complete lines
  and `handle()` queues each command (`computer.safety.started`,
  `gate.assess` starts concurrently, dispatcher runs safety gate → executor in
  order) while the stream continues. `parser.flush()` handles the final line.
  Tests: `tests/test_brain.py::test_commands_dispatch_while_model_is_still_streaming`.
- **ChatGPT provider before this change:** used a single Codex dynamic tool
  `openskydive_commands` with `lines: string[]`. Codex app-server v0.180
  protocol has `item/agentMessage/delta` streaming notifications but only a
  single `item/tool/call` request after the full tool arguments exist (no
  tool-argument delta notification in its generated TS schema). The provider
  therefore yielded all lines only at the end of generation; line execution
  could not overlap Codex generation.
- **After this change:** `chatgpt:` declares no tools (`dynamicTools` removed),
  prompts the model to write command lines directly as assistant text, and
  yields each `item/agentMessage/delta` immediately (with `await asyncio.sleep(0)`
  so the brain dispatcher runs even when deltas are already queued). An
  `item/completed` `agentMessage` backstop yields any unsent suffix. Any tool
  call/approval request still fails closed. Tests verify a line runs in `Brain`
  while the Codex turn is paused mid-generation.
- **Freshness in OpenSkydive:** `server/dispatch.py::stale(cmd, frame, latest, now)`
  rejects commands if the frame is >1.5 s old and display/size changed or the
  target pixel region changed (`stale_target`); `Session.fresh()` waits for a
  frame newer than `fresh_after` (set on stop); `computer.input.nack` stops
  task and requires a fresh frame. Coarser than Skydive's capture-timestamp +
  displayGeneration + steeringRevision model.

### 2.5 Speech-to-text (`audio/stt.py`, `audio/local_speech.py`, `audio/voice.py`)

- `stt="parakeet:v3"` resolves to `LocalTranscription` (`local_speech.py`):
  ONNX Runtime CPU, NeMo Conformer-TDT int8 encoder/decoder, one global model
  and a process-wide lock (one utterance at a time), batch `recognize()` per
  call. No native streaming API in this wrapper. Measured on this host for a
  2.19 s fixture: 0.26 s for 0.77 s audio, 0.27 s for 1.09 s, 0.17 s for
  1.64 s, 0.12 s for 2.19 s (warm model); first load ~1.4 s.
- `audio/voice.py` already had a **CLI-only** `VoicePipeline` with periodic
  partial STT (`partial_every_s`) + `addressed_to_agent`/`intent_complete`
  decisions for early web-voice intent; the server push-to-talk path did not
  use it.
- `audio/vad.py` `EnergyVAD` (30 ms frames, ~500 ms hangover), `heard_speech`
  RMS gate, `clean_transcript`, `is_stop`. Linux client uses its own VAD and
  only sends speech chunks after SpeechStart (including pre-roll) until
  SpeechEnd.

---

## 3. Implemented in this change (brain side, no API keys)

1. **Incremental push-to-talk partial transcripts** (`server/session.py`)
   - While kind 2 push-to-talk audio grows, `_maybe_partial()` schedules at
     most one background local-STT pass every `cfg.partial_every_s` (default
     1.0 s), only when: STT is local (`voice_stays_local(cfg)`, so parakeet /
     whisper-local; cloud STT is never re-uploaded), buffer ≥ 0.5 s
     (24 kHz PCM16), `heard_speech` detects speech, no final transcription is
     running, not in Live mode, and not overflowing the 120 s cap.
   - Each pass transcribes the growing buffer snapshot with `make_stt` and
     emits cumulative text as `live.transcript {role:"user", text, final:false}`
     (capped 400 chars like `LiveAgent`). Unchanged text is not re-emitted.
     A slow pass (> interval) defers the next start by its own duration to cap
     CPU; the `local_speech` lock prevents overlap with a final pass.
   - `input.audio.end` cancels/invalidates any in-flight partial (`partial_gen`),
     runs the existing final `listen()`, which now emits
     `live.transcript {role:"user", text, final:true}` before handling
     stop/listen/start. The final transcript still starts/updates the task as
     before. `stop()`, overflow, invalid PCM, new recording, and `live_start`
     all cancel partial state.
   - Tests: `tests/test_server.py::test_push_to_talk_streams_partial_transcripts_then_final`
     (wire test with growing partials, then final + task start) and
     `test_partial_transcripts_never_upload_to_a_cloud_stt`.

2. **ChatGPT planner streams command lines as text deltas**
   (`providers/chatgpt.py`, `tests/codex_stub.py`)
   - Removed the single-shot dynamic tool; model is instructed to write one
     command per line directly in its reply. `item/agentMessage/delta` chunks
     are yielded immediately; `item/completed` agent-message text is a suffix
     backstop; any tool call/approval still fails closed; thread stays
     read-only/never-approve/ephemeral with no tools.
   - Tests: agent-message deltas stream while a turn is paused; Brain
     dispatches a streamed `click` before the turn completes; text-without-
     trailing-newline still reaches parser flush; existing stub end-to-end
     dry-run task passes without tool calls.

3. **Keyless Live provider check** — `fake:fixture` exists and works offline
   (`live_provider = "fake:fixture"` or `live.start {"provider":"fake:fixture"}`),
   and `LiveAgent` supports transcripts/activity/voice_out/tools; but it is a
   scripted energy-VAD fixture, not speech recognition or planning. It was
   **not** wired as the service default (that would make Live appear functional
   with canned utterances/actions). See §5 Phase 3 for a real keyless local
   live path.

4. **Service verification:** brain restarted and smoke-tested (see final
   report for exact commands); config remains `provider="chatgpt:"`,
   `decider="local"`, `stt="parakeet:v3"`.

---

## 4. What exists vs what is missing (Skydive streaming parity)

| Capability | Skydive (sources above) | OpenSkydive now | Gap / next |
|---|---|---|---|
| Continuous uplink audio | 48 kHz Opus, no client VAD gate; audio_clear | Client sends 24 kHz PCM16 only during speech (Linux VAD); brain buffers until audio.end (PTT) or forwards in Live | Send continuous/short-chunk audio during speech with small VAD blocks; keep live path for realtime; add `audio_clear` to protocol/logic |
| Incremental user transcript | Model gets audio tokens; UI shows live transcript/activity | **New:** local parakeet partial `live.transcript` every ~1 s + final; no `live.activity` yet | Client renders partial/final; optionally emit activity start/stop from local VAD/energy |
| Streaming DSL execution | Server streams `begin/delta/ready/cancelled` updates; typing/ink on delta, clicks/keys on ready; client streams LiveTyping | Planner loop executes each complete line immediately; **chatgpt:** now streams text deltas line-by-line | Protocol only sends whole-line `computer.commands`; no partial typing/ink previews; optional phased-update protocol extension |
| Frame freshness | Capture NTP per frame/command, displayGeneration, steeringRevision, stale_context skip, fresh-frame recheck | Frame ring seq/time; `stale()` 1.5 s + pixel/display check; fresh_after after stop; target re-resolve in Live | Add frame capture timestamp/displayGeneration/steeringRevision fields; tighten stale rules; frame cadence during speech/action |
| Early action before speech ends | Model starts acting mid-utterance; Valen clone uses stable-clause prefix + 140 ms stability | Server waits for `input.audio.end`; CLI `VoicePipeline` has partial intent path only | Early dispatch on stable partial + local VAD segments; upgrade/correct with final or steering; test with fake planner |
| Interruption / barge-in | Physical input wins, NACK, Esc×2, audio_clear, release held keys, cancel stream | NACK → stop task (+ live_stop on escape); local monitor/InputArbiter; planner stream cancelled on stop | Busy-time audio: currently PTT audio ignored? (kind 2 while job runs still buffers? stop clears; user talk while task busy refused busy) — need barge-in queue/cancel; Wayland takeover limitation in client |
| Voice out | Skydive v1 no speech output; optional separate bidi voice; OpenSkydive protocol has kind 3 | `emit_media(3, pcm16 24k)` from LiveAgent `audio_out`; planner uses `say` text, client espeak/notify | Rust `pump()` drops binary frames; no local streaming TTS into kind 3 for planner `say`/`done`; client playout + barge-in not implemented |
| Live provider without keys | Native audio+video into cloud model | `fake:*` scripted only; real providers need keys; local voice blocks them | Phase 3 local coordinator (parakeet + chatgpt planner + local VAD/partial/TTS) or self-hosted omni; do not mislabel fake as real |

---

## 5. Concrete keyless implementation plan

### Phase 1 — done now (safe, tested)
- Local parakeet partial `live.transcript` during PTT; final event from
  `input.audio.end`; local-only, throttled, cancelled on end/stop/live.
- ChatGPT planner streams assistant-text deltas so complete lines execute while
  Codex is still generating.
- Client follow-up (Rust, other agent): in `clients/core`, parse
  `live.state`, `live.transcript`, `live.activity` into variants instead of
  `BrainEvent::Other`; surface user partial/final transcript in
  `voice-status.json`/HUD; decode inbound binary frames and play `MediaKind::VoiceOut`
  (kind 3) PCM16 24 kHz (queue/stream to audio sink, flush on stop/NACK).

### Phase 2 — early dispatch on stable partial + silence gaps (brain + client)
- Keep the local parakeet wrapper batch-only; use it as a segmented streaming
  recognizer: run partial passes every 0.7–1.0 s on the growing buffer (already
  implemented), plus on short silence gaps from a lightweight energy VAD over
  incoming chunks (10–30 ms blocks; endpoint ~400–500 ms as in VALEN).
- Stability rule (works with local decider/fake planner; no cloud):
  consider a partial actionable when either (a) two consecutive partials are
  identical or differ only by trailing filler, or (b) a clause separator/next
  action verb appears ("then click", "and type") and the preceding clause has
  not changed for ~300–500 ms. Start the planner with the stable prefix while
  speech continues; if the final transcript adds/changes content, inject a
  `User said (latest last): …` correction into the next turn via
  `Brain.add_utterance` / task feedback (or cancel and restart if steering not
  supported). Avoid starting on stop words or < threshold confidence.
- Busy-time behavior: when a task is running, keep listening (do not drop
  microphone chunks); a new stable/stop utterance becomes a barge-in: send
  cancel to the planner stream/`turn/interrupt`, release held inputs, keep the
  new utterance as the next task or steering note. Add tests using FakeSTT/WAV
  and FakeProvider/FakeDecider (no ChatGPT calls).

### Phase 3 — local keyless "live" coordinator + voice out (brain; client)
- Implement a local live mode using existing pieces without calling cloud
  providers: a brain-side `LocalStreamingBackend` (or coordinator feeding the
  normal planner) that (1) accepts continuous kind 2 PCM16 chunks, (2) runs
  local `EnergyVAD` with small blocks and local parakeet partials, emitting
  `live.activity`/`live.transcript`, (3) dispatches early/stable segments to
  the `chatgpt:` planner loop (or instant commands), and (4) streams `say`/done
  text through local TTS (if available) as `voice_out` kind 3 frames at 24 kHz
  PCM16 for clients with `voice.out` capability, with stop/barge-in flushing
  the outbound queue.
- If keeping `fake:fixture` for offline demos, only enable it explicitly
  (`live_provider = "fake:fixture"` or per-session `live.start`), never as the
  default for voice.
- Keep frame cadence: while speaking/acting, push change-gated frames at the
  client's current ~1 fps (or faster when screen changes); include capture
  timestamps in `media.frame.meta` so stale checks use capture time.

### Phase 4 — optional protocol extension for phased command updates
- Extend protocol v1 compatibly: add optional fields to `WireCommand`/new
  `computer.command.update` event with `op: begin|delta|ready|cancelled`,
  `input_video_capture_ntp_ms`/`frame_seq`, `steering_revision`; keep
  `computer.commands` whole-line event as fallback. Client can implement
  LiveTyping/ink preview streaming; brain can split long `type`/`point`
  lines into deltas. Add schema + cross-language validation tests.
- Freshness: add `capture_ts`/`display_generation` to frames/commands; reject
  commands based on stale capture time or changed display/instruction revision
  (NACK `stale_context`/`skipped`), matching Skydive §1.3.

### Verification plan (no long ChatGPT-dependent runs)
- Unit/wire tests: `pytest tests/test_server.py tests/test_chatgpt_provider.py
  tests/test_brain.py tests/test_live.py tests/test_voice_local.py
  tests/test_voice_startup.py tests/test_stale_voice.py -q`.
- Live host smoke test: send a fixture WAV as kind 2 frames to the running
  service without `input.audio.end`, observe `live.transcript` partials from
  the real parakeet model; avoid planner turns while ChatGPT/Codex quota is
  limited (resets ~17:46 per main-agent note). Use fake providers for
  end-to-end planner tests.

---

## 6. Residual unknowns / limitations

These cannot be confirmed from the published RE notes without the macOS
Skydive binary and/or a wire capture / server access; they remain unknown:

1. Default capture FPS, encoded resolution, bitrate, keyframe interval, Opus
   packet length (WEN "What remains unknown" 1; AEZ §6.1 only gives setting
   names).
2. Whether the engine consumes every frame or only the newest at each
   scheduling boundary (WEN 2; telemetry name `polling_for_input_frame_ms`
   suggests newest, inferred).
3. What exactly one "inference frame" is: decode step, token budget, or
   generation up to a command boundary (WEN 3).
4. Where H.264/Opus are decoded/embedded and by which encoder/front end
   (WEN 4); exact relationship of served model to API Terra (WEN 5).
5. How audio between two frames is ordered/interleaved with pictures inside
   model context, and jitter-buffer catch-up effects (WEN 6).
6. Whether system audio is sent by default, and what the separate "bidi voice"
   path connects to (WEN 7; AEZ §6.2 / WEN "Voice: two paths").
7. Whether the desktop streams in typing-only sessions (WEN 8).
8. Runtime values/semantics of `displayGeneration`, `steeringRevision`,
   `elapsed_credit`, exact `begin/delta/ready/cancelled` transitions, typing
   byte pacing and cancellation behaviour (reflection/type metadata observed,
   no wire capture).
9. Which parser runs on which backend (`skydive_v1` Transceiver server-parsed
   per WEN correction; local `streaming_parser` exists for other backends —
   exact runtime selection not observed).
10. Safety-probe internals on model activations (official talk/static names
    only; not reproducible locally).
11. Our own measured parakeet latency is host-local to this Linux machine and
    can vary with CPU load; partial cadence/CPU cap should be tuned in
    production.

## 7. Local references
- `src/openskydive/server/session.py` (partial transcript lifecycle, live
  start/stop, listen, emit_media, nack/stop)
- `src/openskydive/providers/chatgpt.py` (streaming assistant deltas, lockdown)
- `src/openskydive/brain/loop.py` (`LineParser` streaming/dispatch)
- `src/openskydive/brain/prompt.py` (one-command-per-line contract)
- `src/openskydive/live/{base,agent,fake,gemini,openai,qwen,resolve}.py`
- `src/openskydive/audio/{stt,local_speech,voice,vad,utterance}.py`
- `protocol/openskydive-protocol.v1.json`
- tests: `tests/test_server.py`, `tests/test_chatgpt_provider.py`,
  `tests/codex_stub.py`, `tests/test_brain.py`, `tests/test_live.py`
