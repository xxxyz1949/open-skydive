# OpenAI Skydive 对齐清单（open-skydive Linux 克隆版）

更新: 2027-01-01 16:40 CST ｜ 范围: 本机 Linux/KDE Wayland 运行链路（`openskydive-brain` + Rust 客户端 + `skydive-hotkey` + TUI 插件 + HUD）

**当前快照（只读检查）**
- `openskydive-brain.service`: active（`openskydive serve` ws://127.0.0.1:8765，provider=chatgpt:，decider=local，stt=parakeet:v3）。
- `openskydive-hotkey.service`: active，日志显示已注册 `ai.openskydive.App` → 绑定 `Ctrl+空格` → ready（此前因旧 scope 崩溃循环，restart counter 225，现已恢复）。
- `~/.local/bin/skydive-hud` 脚本已存在（16:36，Gtk4 Ferris 悬浮窗），但 **`openskydive-hud.service` 不存在/inactive**，HUD 未运行；当前也没有 `openskydive-linux` 语音客户端或 `voice-status.json`。
- 16:35 brain 日志: Codex 返回 “You've hit your usage limit … try again at 5:46 PM”，任务报错后回到监听；真实 drive 点击/输入仍缺最终用户验收证据。

## 对齐表

| Skydive 功能 | Skydive 做法 | 我们的对应实现 | 状态 | 下一步 |
|---|---|---|---|---|
| 启动入口与窗口 | ChatGPT 侧栏左下角图标、Dock 图标、全局快捷键（Mac 默认 Control+Space，可在 Settings > Keyboard shortcuts / Integrations 改）；窗口打开在屏幕顶部居中、可拖到顶角 | `skydive-hotkey` 经 XDG GlobalShortcuts 持有 Ctrl+Space：无会话时 spawn `skydive-start`；HUD 是 KWin 规则固定位置的小螃蟹悬浮窗（脚本有、服务未装）；无 ChatGPT 式图标/停靠栏/拖动定位 | partial | 安装并启用 `openskydive-hud.service`；加 `.desktop` 启动器与 KWin 顶部居中规则；快捷键从配置读取 |
| 启动后/运行中按快捷键 | 同一快捷键打开/最小化；官方博客另称可立即停止并退出；设置里可改 | 运行中再按 Ctrl+Space 写 `~/.openskydive/talk.fifo` 切换监听（空闲时 pause/resume；说话中提前收句；任务执行中被忽略）；硬编码 `CTRL+space` 不可在界面修改 | partial | 忙时把 talk 信号用于暂停/续跑任务而非丢弃；提供快捷键配置项（config.toml/HUD） |
| 停止与退出控制 | 屏幕 Stop 按钮（结束当前任务、不关 Skydive）、“Stop Skydive” 侧栏项、Esc 连按两次（1 秒内；文本框内用 Stop 以免清草稿）、同快捷键；X 仅最小化，Dock 右键 Quit；停止后可继续说/开新任务 | 客户端经 GlobalShortcuts 绑定 Ctrl+Esc → 生成 Esc×2 → KillSwitch 停止并**退出整个会话进程**；X11 另有 Esc×2；HUD 停止按钮调用 `skydive-stop`（`pkill openskydive-linux`）；无“只停任务保留会话”的路径 | partial | 拆分“取消当前任务/释放按键、保持监听”与“结束会话/退出”；HUD 按钮改为 Stop task；加显式 End session/Quit |
| 接管（take-over）与鼠标/键入暂停 | 用户输入永远优先：移动鼠标或开始打字会暂停 Skydive，停手后它可重新接管指针；部分动作可能继续 | 核心 `InputArbiter` 已实现（X11 raw 鼠标 3 次移动/按键/点击→Interrupt NACK；Agent 事件带 EVENT_TAG 过滤），但 KDE Wayland 下 monitor 只有快捷键信号、没有全局输入监听 → **语音会话中实际不生效**；无停手自动恢复 | partial | 在 Wayland 用 evdev/libinput（input 组）或 InputCapture portal 向 `InputArbiter` 供事件；实现暂停→静置后恢复，并补 Wayland 说明 |
| 暂停/恢复与静音 | 移动鼠标/打字暂停；50% 额度弹窗 Continue/Return/Command+D；麦克风图标可静音（后台监听仍计费） | 仅在空闲时 Ctrl+Space 切换监听（paused/listening 写入 voice-status）；任务执行中 busy 忽略 talk；麦克风 armed 即持续采集，无静音开关；无额度暂停 | partial | 增加“暂停执行/恢复”状态机；HUD 加 Mute 与 Pause/Resume 按钮；忙时也接收 talk/输入事件 |
| 边说边做 / 实时流式 | 连续 live video + 原始音频 token 直送模型（无转写步骤），还没说完就执行第一步；随时插话打断/改方向；低延迟 | VAD 检测 900ms 静音→`input.audio.end`→本地 parakeet:v3 转写→Codex 规划→约 1fps 截图循环；必须说完才开始，busy 时丢弃麦克风；**上游 brain 已具 Live 基础设施**（`live.start`、`LiveAgent`、二元 kind 3 语音、barge-in、OpenAI Realtime/Gemini Live），macOS app 已接，但 Linux 客户端未调用，`session.rs` 明确忽略二元语音帧 | missing（上游有底座、Linux 未接） | 短期：部分转写+首句提前规划、忙时接收语音打断；根本：Linux 客户端接 `live.start` + 实时多模态 provider，播放 audio_out，测延迟 |
| 屏幕实时画面 | 整桌面连续 live 视频（动作执行时也持续看），接受慢应用限制 | ScreenCast portal + PipeWire 截屏；语音循环每 1s `capture_once()`，brain 逐轮取最新截图（change-gated），非连续视频流 | partial | 动作期间自适应提高帧率/持续推送新帧并淘汰旧图；或随 Live 后端流式送帧；记录端到端延迟 |
| 语音回复与屏幕文字 | 模型实时语音 + overlay 屏幕文字/注释（比逐轮语音更快迭代）；可让改文字/背景色 | `BrainEvent::Say` → espeak-ng（fallback spd-say）离线朗读 + notify-send + TUI toast + HUD 气泡；机械音、无样式配置、无模型音频播放 | partial | HUD 做实际气泡 overlay；可选更好 TTS 或接 Live audio_out 播放；加文字/配色设置 |
| HUD/悬浮层 | 屏幕悬浮层显示文字、指针、绘图、注释；顶部居中、可拖动、含 Stop/输入框/麦克风/波形；X 最小化 | `skydive-hud` 脚本轮询 `voice-status.json`（200ms）绘制状态/你/Skydive/错误，× 仅隐藏到下一 seq，停止按钮杀客户端；`skydive-tui/tui.js` 在 OpenCode 内 250ms 轮询弹 toast；Wayland 不能自定位/置顶，依赖 KWin 规则。**HUD 服务当前未安装未运行，voice-status.json 未生成** | partial | 建 `openskydive-hud.service` 并启用；加输入框、Mic/Mute、Stop task；立即做一次真实语音会话验证 HUD/TUI/toast/状态文件 |
| Guide 模式（教我怎么做） | “Where do I change chart type?” 只指/圈/写注释不动手；同一会话可接着说 “Can you turn it on for me?” 切到代操作；画圈教 layer mask | brain 有 Guide 模式（`GUIDE_PROMPT`、禁止执行、拒绝点击/输入）且 macOS app 有 Guide+DrawOverlay；Linux 语音启动硬编码 `--mode drive`，会话中不能切换 Guide/Drive；Rust 客户端未声明 `draw` 能力，也不渲染 `point`（作 noop），Linux 上 Guide 实际不可见 | missing（Linux；上游/macOS 部分有） | 支持 `--mode guide` 或运行中切模式；Linux 实现绘制 overlay 并按能力协商补 `draw`/point 渲染 |
| 屏幕绘图/标注/答案卡 | box/circle/arrow/step/label/card/text/pen/marker/erase/clear/answer；文字说明、圈重点、逐步 badge；可悬停左上角 X 删除或叫它清除；可让改样式 | brain `draw.py` 支持全部 x-draw 指令并下发给声明 `draw` 的客户端；macOS `Draw.swift/DrawOverlay.swift` 已实现；Linux/Windows `lines.rs` 明确 `TODO(draw)` 未实现、不声明能力，brain 回退到 point/v1 ink 但客户端仍不画 | missing | 在 Linux 实现透明点击穿透 overlay（每显示器，wl-layer-shell 或 X11），渲染 x-draw 全指令与淡出/keep；上报 `draw` 能力、回传 `draw.event`（user 关闭/清除）；支持悬停 X 热点 |
| 安全确认（发消息/永久删除等） | 发送消息、永久删除文件等动作前暂停几秒请用户 review；实时安全检查可先阻断不安全动作 | brain safety gate 已能对删除组合键、多行 Return、风险模型判分产生 `confirm.request`；但 `skydive-start` 默认 `--auto-approve` → 客户端 `ConfirmPolicy::Approve` 一律批准，无展示/等待；不加参数默认 Deny | partial | 去掉默认 `--auto-approve`；HUD 做确认 pill（摘要 + 3 秒倒计时/Approve/Deny），auto-approve 仅保留为显式调试选项 |
| 实时安全护栏 | 每步小快检查 + 高风险升级到更强推理模型；可阻止回复或动作；系统卡有 Skydive 附录 | 本地离线 `decider=local`（规则 + 本地判分）+ 提示词注入防护（屏幕文本视为不可信数据）+ 危险命令拒绝；非双级实时模型护栏 | partial | 可选配置云端决策模型（保留本地回退）；把 verdict 写入状态供 HUD 显示；测 prompt-injection 用例 |
| 权限与首次设置 | macOS 26+: Screen Recording + Accessibility/Device Control & Data Access + 可选麦克风，System Settings 管理；Windows 10 2004+/11 设置引导；设置菜单改权限 | ScreenCast + RemoteDesktop + GlobalShortcuts portal 弹窗（已注册 app id，冒烟测试通过）；drive 需显式 `--consent-drive`；语音模式必开麦；无 Linux onboarding/doctor/权限设置页 | partial | 加 `openskydive doctor --voice`/onboarding 检查 portal、快捷键、麦克风、STT；提供 mic 开关说明与 portal 重授权指引 |
| Command+D 语音/打字切换 | Mac 上 Skydive 激活时 Command+D 在 Voice 与 Typing 间切换；可点麦克风/波形开始结束；同一会话随时切换 | 无 Command+D、无会话内文本输入；`--voice` 纯语音，`skydive-start --text` 是另起非语音文本任务；TUI 插件只读 toast | missing | 给运行中会话加控制通道（HUD 输入框/TUI/unix socket）发送文本指令；GlobalShortcuts 增绑切换/静音键（如 Super+D、Ctrl+M） |
| 边执行边输入后续指令 | 语音开始后仍可在文本框打字追加指令（即使焦点在别的 app，点回 Skydive 输入框即可）；可说话打断改需求 | 任务 busy 时 voice.rs 停止消费麦克风且无文本入口；只能等任务结束或 Ctrl+Esc 结束 | missing | 忙时接收语音/文本 → `input.nack`/planner interrupt 或排队，保留会话上下文；补 HUD 输入框 |
| 自定义指令 | Skydive settings > Custom instructions > Edit（例：“Use Apple Mail for email”） | Linux 无配置项/UI；brain prompt 固定模板 | missing | `config.toml` 加 `custom_instructions`，注入 planner/Guide 提示词；HUD 提供编辑入口 |
| 记忆重置 | Integrations > Skydive > Memory > Reset Skydive's memory | 上游有 `memory.set` 与 app-only notes（macOS Settings > Privacy > Memory；Windows `notes set/list/remove`）；Linux 语音链路未使用、无重置 | missing | Linux 增加 notes 存储/`memory.set` 注入与 CLI/HUD 重置；开会话可带 per-app 记忆 |
| 鼠标/操作速度 | Action speed: Deliberate / Balanced（默认）/ Fast，控制点击、键入、指针移动；也可定制 mouse speed；与 Model speed 独立 | Linux 无速度配置，输入时序固定 | missing | 加 `action_speed` 三档配置，作用于指针插值/点击/键入节奏，并写单测 |
| 模型速度 | Default（默认）/ Fastest（仅 Pro 500，耗额度更快）；改后下次 stop 生效；模型固定 GPT-6.1 Terra | `~/.config/openskydive/config.toml` 可设 provider（当前 `chatgpt:` 经 Codex CLI）；无 Default/Fastest 档位或 effort 配置，无 HUD 设置页 | partial | 暴露 provider/model/effort 配置说明与预设；HUD 显示当前 provider |
| 额度提示与暂停 | 共享 ChatGPT/Codex 额度；一连接及约每分钟检查；10–40% 提示 20s 自动消失；首次达 5h/周额度 50% 暂停任务、停听并问 Continue（Return 续跑、Command+D 续跑并开麦）；60–90% 续跑后提示；100% 警告/积分；“Out of usage” 结束会话；后台监听计费 | 无本地计时/百分比提示/50% 暂停/积分逻辑；完全依赖 Codex 返回错误（本次 16:35 撞额度 → error toast/HUD error，客户端自动重新 armed）；无继续确认 | missing | HUD 对 hard limit 显示明确不可重试状态并停止无效重试；本地统计 listening/acting 秒数并显示；按需加 50% 确认暂停 |
| 隐私与数据留存 | 不保存/不训练屏幕视频与麦克风音频；安全标记时可能保留转写、屏幕文字摘要、动作记录；新开 ChatGPT/Codex 对话按普通设置；仅 listening 时听、只看当前屏幕 | 麦克风仅本地 parakeet 转写、不存原始音频；无遥测；截图经 provider(Codex/ChatGPT) 外发；`runs/*.jsonl` 保存提示词、模型回复、命令与判定；`voice-status.json` 保存 heard/said | partial | 文档化留存与外发范围；给 runs 加保留期/清理命令；HUD 明示“屏幕将发送给 provider”；确保持续监听状态可见 |
| 平台可用性 | macOS 26+、Windows 10 2004+ (19041)/11；Pro/Business Premium 分地区；暂不支持 pinch zoom；受慢应用限制 | Linux KDE Wayland（Fedora 45/Plasma 6.8.1）Rust 客户端 + Python brain；上游含 macOS SwiftUI app、Windows Rust 客户端（但无 draw） | done（平台替代实现；功能仍见上） | 打包 `.desktop`/安装脚本；GTK/GNOME 与 X11 上验证 portal 路径 |
| 运行可靠性/持续可用 | 桌面应用常驻，Stop 只停任务，随时可再用 | 最近修复 hotkey 崩溃循环（service 现 active ready）；HUD 未启动；无活动客户端；真实 drive 动作尚未验收；额度恢复前语音任务会失败 | partial | 启用 HUD 服务后做一次端到端验收（Ctrl+Space → HUD/TUI toast → 说话 → 真实点击/输入 → Stop task）；把成功证据写入 loop-status |

## Top 5 差距（按 “same effect” 影响排序）

1. **边说边做 / 实时连续音视频流（missing）** — Skydive 的核心体感是 live video + 原始语音直通模型、未说完就开做、可随时插话。我们现在是 VAD 静音→parakeet 转写→Codex 规划→1fps 截图的回合制，且 busy 时丢弃麦克风。上游已有 `live.start`/`LiveAgent`/barge-in/二元语音帧底座但 Linux 客户端未接。先接控制/播放与忙时打断，再评估用实时 provider 替换 chatgpt: 规划链路。
2. **Guide 模式 + 屏幕绘图/标注 overlay（missing）** — “show me how” 是 Skydive 与普通 computer-use 的分水岭。brain 已有 Guide 与完整 x-draw，macOS 已有 DrawOverlay；Linux 客户端 `TODO(draw)`、无 overlay、voice 启动锁死 drive。需要 Linux overlay（box/circle/arrow/step/label/card/answer/pen/erase、悬停 X/清除、draw.event）与 Guide/Drive 切换。
3. **安全确认 + 用户接管/暂停/任务级 Stop（partial→安全与信任硬伤）** — 当前 `skydive-start` 默认 `--auto-approve`，发送/删除等确认被静默放行；KDE Wayland 下鼠标/打字接管监听缺失；Ctrl+Esc/HUD 停止直接杀会话而不能只停任务。需要 Wayland 输入监听、HUD 确认 pill（倒计时/批准/拒绝）、任务级停止与释放输入。
4. **混合输入与偏好设置（missing）** — 缺 Command+D 语音/打字切换、运行中文本/语音追加指令、麦克风静音、自定义指令、鼠标/操作速度、记忆重置。这些直接决定“像 Skydive 一样顺手”。先打通 HUD/TUI → 活动会话的文本控制通道和静音/切换快捷键，再加 config 项与设置入口。
5. **常驻 HUD 与额度体验落地（partial）** — HUD 脚本已有但服务未安装未运行、voice-status 未生成、TUI 仅在 OpenCode 内可见；额度撞限时只报错自动重试（当前到 17:46 才恢复）。需立刻启用 `openskydive-hud.service`、完成一次真实 HUD+TUI+drive 验收，并在 HUD 显示额度/限额状态、避免无效重试。

## 来源
- OpenAI, “Meet Skydive” (2026-12-14, Windows 2026-12-18 更新): https://openai.com/index/meet-skydive
- OpenAI Help Center, “Using Skydive on Mac and Windows”: https://help.openai.com/en/articles/20001745-using-skydive-on-mac-and-windows
- ChatGPT/Codex Docs, “Skydive”: https://learn.chatgpt.com/docs/features/skydive
- OpenAI Help Center, “Skydive holiday promo”: https://help.openai.com/articles/20001753
- AgentDuck guide (2026-12-14): https://agentduck.dev/guides/openai-skydive-chatgpt-computer-use
- The Decoder (2026-12-19/20 更新，标题与摘要可见): https://the-decoder.com/openai-launches-skydive-to-let-chatgpt-control-computers-via-live-video
- 本地: `~/open-skydive-loop-status.md`, `~/open-skydive/LOCAL_SETUP.md`, `clients/linux/src/{voice,monitor,lib,input}.rs`, `clients/core/src/{session,safety,lines}.rs`, `src/openskydive/{brain,live,draw.py,config.py}`, `~/.local/bin/skydive-{hotkey,start,stop,hud}`, `~/.config/opencode/plugins/skydive-tui/tui.js`, `~/.config/openskydive/config.toml`
