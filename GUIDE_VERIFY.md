# Guide-mode drawing overlay verification

- Date: 2027-01-01 16:56–16:58 CST
- Environment: KDE Wayland, `DISPLAY=:0`, `WAYLAND_DISPLAY=wayland-1`, `XDG_RUNTIME_DIR=/run/user/1000`; panel `1862x1164` logical @ scale 1.65 (`3072x1920` physical)
- Brain: `openskydive-brain.service` active on `ws://127.0.0.1:8765/v1/session`, `provider=deepseek:deepseek-flash`, `decider=local`
- Scope: runtime verification only. No files under `clients/**`, `src/**`, `~/.config`, systemd units, other launchers or docs were modified by this work. Only this file and `~/.local/bin/skydive-guide` were added. (Other agents had concurrent uncommitted edits under `src/`/`tests/` during this run; those were not touched here.)

## 1. Extraction path + overlay rendering (real display)

### 1.1 Rust tests (extraction/embed, protocol, draw board, session integration)

```bash
cargo test --locked --manifest-path ~/open-skydive/clients/Cargo.toml -p openskydive-client-core --lib
cargo test --locked --manifest-path ~/open-skydive/clients/Cargo.toml -p openskydive-linux --lib --features pipewire
```

Results:
- core: **28 passed; 0 failed**
- linux (`--features pipewire`): **39 passed; 0 failed**, including:
  - `draw_overlay::tests::snapshot_has_circle_arrow_highlight_and_clear`
  - `draw_overlay::tests::erase_and_expired_items_leave_the_snapshot`
  - `draw_overlay::tests::parses_and_exposes_all_shape_names`
  - `draw_overlay::tests::drawing_works_in_dry_run_guide_and_drive_without_posting` (client always sends capability `draw`; every draw ack has `observed.via="overlay"`; no input posted in DryRun/Guide/Drive; `clear` empties board + snapshot)
  - `draw_overlay::tests::element_drawing_resolves_the_table_and_follows_the_element`

### 1.2 Real `OverlayBackend` extraction harness

Built a minimal external harness `/tmp/opencode/overlay-harness` (outside the repo) that calls the real
`openskydive_linux::draw_overlay::OverlayBackend::new("/home/xxxyz")` and `DrawBackend::sync()` with a non-empty `DrawBoard` on the real display:

```bash
/tmp/opencode/harness-target/debug/overlay-harness /home/xxxyz
```

Observed while the harness ran:
- `~/.openskydive/draw-overlay.py` was created (16,764 bytes) and `cmp` against `clients/linux/draw_overlay.py` → **byte-identical**.
- `~/.openskydive/draw.json` was written (`seq=1`, circle snapshot).
- Child spawned: `python3 /home/xxxyz/.openskydive/draw-overlay.py /home/xxxyz/.openskydive/draw.json`.
- Harness exited `0` (`sync ok: snapshot and helper written, helper spawned`); `OverlayBackend::Drop` killed the child (no helper left).

Log: `/tmp/openskydive/harness.log`.

### 1.3 Extracted helper renders a full sample

Sample snapshot `/tmp/openskydive/guide-sample-draw.json` (5 kept items, `screen 1862x1164`):
- `circle` red around (390,450), r=90
- `arrow` orange `(500,560) -> (780,400)`, label "Click here"
- `highlight` yellow `(150,300,340,300)`
- `label` blue "Settings button" at (160,640)
- `card` green `(1120,620,560,220)` with multi-line Settings instructions

Run:

```bash
python3 ~/.openskydive/draw-overlay.py ~/.openskydive/draw.json > /tmp/openskydive/helper.log 2>&1 &
# after 2.5 s:
/usr/bin/spectacle -b -n -f -o /tmp/openskydive/guide-shot.png
```

Results:
- Screenshot exists: **`/tmp/openskydive/guide-shot.png`** (889,442 bytes, 3072x1920). Baseline for comparison: `/tmp/openskydive/baseline.png`.
- Helper process stayed alive at 2.5 s and 4.5 s (`ps`: `python3 ~/.openskydive/draw-overlay.py ...`).
- Helper log `/tmp/openskydive/helper.log`: only `DeprecationWarning: Gdk.Surface.set_opaque_region is deprecated` (line 161); **no Traceback**.
- Pixel diff vs baseline + visual check confirmed all five elements painted at the expected logical positions (red circle stroke, yellow highlight border/fill, orange arrow + pill, label pill "Settings button", dark green-bordered card with wrapped text). The transparent overlay window was captured by Spectacle on the real KDE Wayland session.

Cleanup: helper process killed; `python3 .*draw-overlay.py` confirmed absent; `~/.openskydive/draw.json` restored from `/tmp/openskydive/draw.json.orig` (pre-existing empty snapshot, 81 bytes); extracted `~/.openskydive/draw-overlay.py` removed (it is re-extracted by the client on first draw). Screenshots/logs kept under `/tmp/openskydive/`.

## 2. End-to-end Guide flow against the real brain

Note: `openskydive-linux --fake` does **not** attach the draw overlay (`clients/linux/src/lib.rs` `main()` uses `runner::run(...)` for `--fake`, and `--voice` refuses `--fake`). The real backend on Wayland starts with ScreenCast/RemoteDesktop portal dialogs, so to avoid blocking on portal dialogs the brain side was exercised with a scripted WebSocket client (`/tmp/openskydive/guide_ws_verify.py`, run with `~/open-skydive/.venv/bin/python`):

- `session.create`: `mode="guide"`, `modes=["dry-run","guide"]`, `capabilities=["ax.query","draw"]`, `platform="linux"`, `input_backend="dry-run"`, one 1280x800 display.
- Sends a real JPEG frame as media kind 1 (`HEADER ">BdI"`, seq starting at 1) + `media.frame.meta`.
- Sends `input.text.append` with the task text.
- Acknowledges every `computer.commands` with `computer.command.results` (`ok=true`, `observed.via="overlay"`), records every event to JSONL.
- Mock screens: `/tmp/openskydive/guide-screen.jpg` ("Photo Studio" with top-right blue `⚙ Settings` button) and `/tmp/openskydive/guide-screen-settings.jpg` (Appearance page with Theme Light/Dark and Dark mode toggle).

`session.created` in every run: `brain=openskydive/0.2`, `provider=deepseek:deepseek-flash`, `decider=local`.

| Run | Session ID (run JSONL in `~/open-skydive/runs/<id>.jsonl`) | Task | `computer.commands` lines emitted (`mode="guide"`) |
|---|---|---|---|
| 1 | `s_643948d68a534857b8d447e63177fafd` | "show me where the settings button is" | `answer "The Settings button is in the top-right corner …"`, `point 1148 29 "Settings button"`, `box 1036 12 224 36 "Settings"` |
| 2 | `s_905a9f8f46be46e6bec9a3431033243c` | same + follow-up "show me how to change the theme to dark mode" | task 1: `answer`, `point 1146 29 "Settings button"`, `box 1036 12 224 36 "Settings"`; task 2: `answer "The theme setting isn't visible … 1. … 2. … 3. …"`, `point 1146 29 "Click Settings"`, `step 1 1146 29 "Open Settings"`, `box 1036 12 224 36 "Settings button"` |
| 3 | `s_2b343c05e432471d90e2dbafe4fae247` | "show me how to turn on dark mode" (Appearance page) | `answer "You're already on the Appearance page … Click the toggle switch …"`, `step 1 1139 422 "Click the toggle"`, `arrow 972 422 1126 422 "Dark mode switch"`, `box 1075 392 122 60 "Toggle here"` |
| 4 | `s_2e0f56a403a643f8b678c855161834f6` | "circle the dark mode toggle and add a label pointing to it" + follow-up "highlight the accent colour section" | task 1: `circle 1139 424 42 "Dark mode toggle"`, `label 1139 376 "Dark mode toggle"`; task 2: `answer "The Accent colour section …"`, `box 300 512 915 108 "Accent colour section" keep`, `point 716 556 "Accent colour"` |

Confirmed draw shapes emitted in `computer.commands`: **answer, box, circle, arrow, step, label, point** (plus `keep` option). `highlight` and `card` are supported by the Rust draw board/helper and were rendered in section 1.3; DeepSeek chose `box`/`answer` forms in these runs. Every command was acked `ok=true` with `observed.via="overlay"`; tasks ended `done`; no `error` events. All commands ran in `mode="guide"` and no acting verbs were emitted.

Evidence files:
- Brain run JSONL (primary): `~/open-skydive/runs/s_643948d68a534857b8d447e63177fafd.jsonl`, `s_905a9f8f46be46e6bec9a3431033243c.jsonl`, `s_2b343c05e432471d90e2dbafe4fae247.jsonl`, `s_2e0f56a403a643f8b678c855161834f6.jsonl`
  - Copies: `/tmp/openskydive/brain-run-s_*.jsonl`
  - `action` records contain command lines + `verdict:"allow"`; `task_start` has `mode:"guide"`; `run_done` has `status:"done"`. Example from run 4: `circle 1139 424 42 "Dark mode toggle"`, `label 1139 376 "Dark mode toggle"`, `answer "…"`, `box 300 512 915 108 "Accent colour section" keep`, `point 716 556 "Accent colour"`.
- Scripted WS client logs: `/tmp/openskydive/guide_ws_verify.py`, events `/tmp/openskydive/guide-ws-events-run{1..4}.jsonl`, summaries `/tmp/openskydive/guide-ws-summary-run1-first.json` (run 1) and `guide-ws-summary-run{2..4}.json`, stdout logs `/tmp/openskydive/guide-ws-run.log` (run 1) and `guide-ws-run{2..4}.log`.

## 3. Guide voice launcher and how to trigger Guide by voice

New launcher: **`~/.local/bin/skydive-guide`** (executable; same brain-start hookup as `skydive-start`, passes explicit args through):

- Default arguments: `--voice --mode guide --auto-approve` (`--consent-drive` is only required/used for Drive; Guide posts nothing).
- Existing `~/.local/bin/skydive-start`, `skydive-stop`, hotkey daemon, systemd units and config were **not** modified (`skydive-start` still defaults to `--voice --mode drive --consent-drive --auto-approve`).
- Syntax check passed (`bash -n`), and the Rust client accepts those flags (`openskydive-linux --voice --mode guide --auto-approve --text x` only fails on the intended `--voice replaces --text` rule).
- `voice::run()` sets `cfg.mode = a.mode` (guide), attaches `OverlayBackend::new(&home)` (`set_draw_backend`), and `require_monitor` permits Guide without a stop shortcut because Guide posts nothing.

How to trigger Guide by voice:
1. Run `~/.local/bin/skydive-guide` in a terminal (or via a desktop launcher); approve the ScreenCast portal dialog once if prompted. It starts the brain if needed and runs `openskydive-linux --voice --mode guide --auto-approve`.
2. When the client logs `voice mode: speak now …` (and HUD/TUI shows listening), speak a guiding request, e.g. **"show me how to turn on dark mode"**, **"where is the settings button"**, **"show me where the settings button is"**. The brain answers with an answer card and draws on screen via `~/.openskydive/draw-overlay.py` + `~/.openskydive/draw.json`; the client acks each draw as `observed.via="overlay"` and never posts input.
3. After each task the mic re-arms for follow-ups ("show me how to …"). `Ctrl+Space` pauses/resumes listening or ends an utterance early (via `talk.fifo`); `Ctrl+Esc` stops the session. Note: pressing `Ctrl+Space` with no session running still launches the existing drive `skydive-start`; start `skydive-guide` first to have the hotkey control the Guide session.

## 4. Bugs / caveats

- **No blocking bugs found** in the overlay runtime or Guide brain flow. Extraction, spawning, rendering and acknowledgements all work.
- Minor (cosmetic, non-blocking): `~/.openskydive/draw-overlay.py` line 161 calls deprecated `Gdk.Surface.set_opaque_region`, printing a `DeprecationWarning` to stderr on startup. Removing/guarding that call would silence it; rendering is unaffected.
- `icon=` option in draw specs is carried through `draw.json` but the GTK helper does not paint icons (label/card text still renders). Cosmetic parity gap.
- The Linux Rust session treats `point X Y "label"` as a non-input no-op (`observed.via="noop"`); it does not render the pointer overlay/label. Guide `answer` + `circle`/`box`/`arrow`/`step`/`label` draw commands do render. Adding `point_at` → a transient overlay label in `run_draw` (or `run()`) would close this gap.
- `--fake` intentionally has no draw backend; real voice Guide browsing needs Wayland portals and microphone, which were not exercised live here (Rust voice/overlay wiring covered by tests + extraction harness + scripted WS brain runs). Scripted client frames were synthetic 1280x800 JPEGs, not real screenshots of the KDE desktop.
