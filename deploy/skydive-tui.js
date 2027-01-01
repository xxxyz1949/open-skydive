// Skydive HUD for the OpenCode TUI.
// Mirrors ~/.openskydive/voice-status.json written by the OpenSkydive voice
// client: live partial transcripts while speaking, what you said (heard),
// what the agent answered (said), errors, and session state.

const HUD_MAX_CHARS = 200;

function cleanHudText(value) {
  return String(value ?? "")
    .replace(/[\u0000-\u001f\u007f]+/g, " ")
    .replace(/\s+/g, " ")
    .trim();
}

function clipHudText(value, max = HUD_MAX_CHARS) {
  const chars = Array.from(cleanHudText(value));
  if (chars.length <= max) return chars.join("");
  return "…" + chars.slice(-(max - 1)).join("");
}

function formatHud(state, partial) {
  if (state === "hearing" || state === "transcribing") {
    const p = clipHudText(partial);
    if (p) return `🎙 ${p}`;
    return state === "transcribing" ? "✍ 转写中…" : "🎙 在听你说…";
  }
  if (state === "listening") return "🎙 正在听… 直接说话";
  if (state === "working") return "⚙ Skydive 处理中…";
  if (state === "paused") return "⏸ 已暂停";
  return "";
}

export default {
  id: "skydive-tui",
  async setup(context) {
    const fs = require("fs");
    const os = require("os");
    const path = require("path");
    const file = path.join(os.homedir(), ".openskydive", "voice-status.json");
    const read = () => {
      try {
        return JSON.parse(fs.readFileSync(file, "utf8"));
      } catch {
        return null;
      }
    };

    let seq = null;
    let state = "";
    let partial = "";
    let heard = null;
    let said = null;
    let error = null;
    let lastToastKey = "";
    let announcedListening = false;
    let speechToastShown = false;
    let hudText = null;
    let setHudText = null;
    let unregisterSlot = null;
    let slotActive = false;

    const currentHud = () => formatHud(state, partial);
    const syncHud = () => {
      if (!setHudText) return;
      try {
        setHudText(currentHud());
      } catch {}
    };
    const toast = (message, variant, duration = 6000) => {
      try {
        const key = `${variant ?? ""}\u0000${message}`;
        if (key === lastToastKey) return;
        lastToastKey = key;
        context.ui.toast.show({ title: "Skydive", message, variant, duration });
      } catch {}
    };

    // Seed from the current file without toasting (ignore initial content).
    const seed = read();
    if (seed) {
      seq = seed.seq ?? 0;
      state = typeof seed.state === "string" ? seed.state : "";
      partial =
        typeof seed.partial === "string" &&
        (state === "hearing" || state === "transcribing")
          ? seed.partial
          : "";
      heard = seed.heard ?? null;
      said = seed.said ?? null;
      error = seed.error ?? null;
      if (state === "hearing" || state === "transcribing") {
        speechToastShown = Boolean(cleanHudText(partial));
      }
    }

    // Optional reactive slot above the session composer: live partial
    // transcript + session state. Uses the host-mapped Solid runtime and JSX
    // runtime so this plain .js plugin needs no JSX or top-level import.
    if (typeof context?.ui?.slot === "function") {
      try {
        const [solid, jsxRuntime] = await Promise.all([
          import("solid-js"),
          import("@opentui/solid/jsx-runtime"),
        ]);
        const createSignal = solid?.createSignal;
        const Show = solid?.Show;
        const jsx = jsxRuntime?.jsx ?? jsxRuntime?.default?.jsx;
        if (
          typeof createSignal === "function" &&
          typeof jsx === "function" &&
          Show
        ) {
          const [text, setText] = createSignal("");
          hudText = text;
          setHudText = setText;
          setText(currentHud());
          const render = () => {
            try {
              return jsx(Show, {
                get when() {
                  return Boolean(hudText());
                },
                get children() {
                  return jsx("text", {
                    wrapMode: "none",
                    truncate: true,
                    get children() {
                      return hudText();
                    },
                  });
                },
              });
            } catch {
              return null;
            }
          };
          const unregister = context.ui.slot({
            append: "session.composer.top",
            render,
          });
          if (typeof unregister === "function") unregisterSlot = unregister;
          slotActive = true;
        }
      } catch {
        // Missing/different slot or Solid runtime: fall back to one partial
        // toast when speech is first detected.
      }
    }

    const poll = () => {
      const doc = read();
      if (!doc || typeof doc !== "object") return;
      const nextSeq = doc.seq ?? 0;
      if (nextSeq === seq) return;
      seq = nextSeq;

      if (doc.heard && doc.heard !== heard) {
        heard = doc.heard;
        toast(`✓ 收到: ${doc.heard}`, "info");
      }
      if (doc.error && doc.error !== error) {
        error = doc.error;
        toast(`! ${doc.error}`, "warning");
      }
      if (doc.said && doc.said !== said) {
        said = doc.said;
        toast(`Skydive: ${doc.said}`, "success");
      }

      const nextState = typeof doc.state === "string" ? doc.state : "";
      const nextPartial =
        typeof doc.partial === "string" ? doc.partial : null;
      const speech =
        nextState === "hearing" || nextState === "transcribing";

      if (nextState && nextState !== state) {
        state = nextState;
        if (nextState === "stopped") {
          toast("会话已结束", "warning");
          announcedListening = false;
          speechToastShown = false;
        } else if (nextState === "listening") {
          if (!announcedListening) {
            announcedListening = true;
            toast("正在听… 直接说话", "info");
          }
          speechToastShown = false;
        } else if (!speech) {
          speechToastShown = false;
        }
      }

      if (speech) {
        const p = nextPartial ?? "";
        if (p !== partial) {
          partial = p;
          if (!slotActive && !speechToastShown && cleanHudText(partial)) {
            speechToastShown = true;
            toast(`听到: ${cleanHudText(partial)}`, "info", 4000);
          }
        }
      } else {
        partial = "";
        if (nextState === "working" || nextState === "paused") {
          speechToastShown = false;
        }
      }
      syncHud();
    };

    const timer = setInterval(poll, 250);
    return () => {
      clearInterval(timer);
      try {
        if (typeof unregisterSlot === "function") unregisterSlot();
      } catch {}
      unregisterSlot = null;
      setHudText = null;
      hudText = null;
    };
  },
};
