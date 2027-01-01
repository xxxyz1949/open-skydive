"""DeepSeek Chat Completions (OpenAI format), streamed.

`deepseek:deepseek-flash` always names the newest Flash model, which reads
images. `deepseek-v4-pro` is text only, so it cannot plan from the screen."""

from __future__ import annotations

from typing import Sequence

from ..commands import NORM1000
from .base import Frame, Message, ProviderError
from .openai_compatible import OpenAICompatibleProvider

# DeepSeek tends to wait/inspect between clicks and repeat actions already
# confirmed; append short operating rules to the planner system prompt.
PLANNER_GUIDANCE = """

Planner rules for DeepSeek:
- Start acting immediately. When the remaining steps are clear, write them all in this turn (at most 6 lines), ending with done "summary" when the task is complete.
- Never repeat a command or click coordinates already listed under Confirmed commands: it already ran. If no new action is clear, finish with done "summary" or say what is blocking you.
- Use inspect only when a detail in the screenshot is genuinely unreadable. After an inspect, act on what the zoomed image showed; never inspect the same region twice and do not follow inspect with wait.
- Use wait only while the screen is visibly mid-transition; do not use wait or inspect instead of acting or finishing.
- In dry-run mode the screenshot never changes: never write wait or inspect; emit the requested steps and then done "summary".
"""


def with_planner_guidance(messages: Sequence[Message], guidance: str = PLANNER_GUIDANCE) -> list[Message]:
    """Copy messages with the guidance appended to the planner system prompt.

    Guide mode uses a different prompt and command set (no click/done), so it
    is left untouched."""
    out: list[Message] = []
    seen_system = False
    for m in messages:
        if m.role == "system":
            seen_system = True
            if "You are OpenSkydive" in m.content and "Guide mode" not in m.content:
                out.append(Message(m.role, m.content + guidance))
            else:
                out.append(m)
        else:
            out.append(m)
    if not seen_system:
        out.insert(0, Message("system", guidance.strip()))
    return out


class DeepSeekProvider(OpenAICompatibleProvider):
    vendor = "deepseek"

    def __init__(self, model: str, api_key: str | None, base_url: str):
        super().__init__(model, api_key, base_url)
        # Asked for pixels, deepseek-flash often misses vertically; on the
        # 0-1000 grid it lands on the target.
        self.coordinate_space = NORM1000

    def headers(self) -> dict[str, str]:
        if not self._key:
            raise ProviderError("no DeepSeek API key (set DEEPSEEK_API_KEY)")
        return super().headers()

    def payload(self, messages: list[Message], images: Sequence[Frame], max_tokens: int) -> dict:
        p = super().payload(with_planner_guidance(messages), images, max_tokens)
        # Thinking is on by default at high effort. It would delay the first
        # command and can use up max_tokens before any command is written.
        # `reasoning_effort` is omitted on purpose: `thinking` takes precedence
        # and sending both is redundant (DeepSeek docs).
        p["thinking"] = {"type": "disabled"}
        # Non-thinking mode honours temperature; 0 makes the control loop
        # repeatable instead of drifting into click/wait/inspect cycles.
        p["temperature"] = 0.0
        return p


def create(model: str, config) -> DeepSeekProvider:
    return DeepSeekProvider(model, config.api_key("deepseek"), config.base_url("deepseek"))
