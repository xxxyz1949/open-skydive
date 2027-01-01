"""DeepSeek provider payload/guidance and serve warm-up tests (no network)."""

import asyncio
import json

import httpx
import pytest

from openskydive import cli
from openskydive.audio import local_speech as speech
from openskydive.commands import NORM1000
from openskydive.config import Config
from openskydive.providers import _http, get_provider
from openskydive.providers.base import Message
from openskydive.providers.deepseek import PLANNER_GUIDANCE, with_planner_guidance

FRAME = type("F", (), {"data_url": lambda self: "data:image/jpeg;base64,AAAA"})()
SYSTEM = "You are OpenSkydive, an agent that operates a computer.\n"
MSGS = [Message("system", SYSTEM), Message("user", 'Task: open settings\nMode: dry-run')]


def sse(events):
    body = "".join(f"data: {json.dumps(e)}\n\n" for e in events) + "data: [DONE]\n\n"
    return httpx.Response(200, content=body.encode(), headers={"content-type": "text/event-stream"})


@pytest.fixture
def mock(monkeypatch):
    seen = []

    def install(handler):
        def wrapped(request):
            seen.append(request)
            return handler(request)

        c = httpx.AsyncClient(transport=httpx.MockTransport(wrapped))
        monkeypatch.setattr(_http, "client", lambda base_url="": c)
        return seen

    return install


def collect(provider, messages=MSGS, images=(FRAME,), max_tokens=321):
    async def go():
        return [c async for c in provider.stream(messages, images=images, max_tokens=max_tokens)]

    return asyncio.run(go())


def test_deepseek_payload_fields_and_guidance(mock, monkeypatch):
    seen = mock(
        lambda r: sse(
            [
                {"choices": [{"delta": {"content": "click 1 2\n"}}]},
                {"choices": [], "usage": {"prompt_tokens": 3, "completion_tokens": 1}},
            ]
        )
    )
    monkeypatch.setenv("DEEPSEEK_API_KEY", "d")
    p = get_provider("deepseek:deepseek-flash", Config())
    assert p.coordinate_space == NORM1000
    assert collect(p) == ["click 1 2\n"]

    body = json.loads(seen[0].content)
    assert body["model"] == "deepseek-flash"
    assert body["stream"] is True and body["max_tokens"] == 321
    assert body["thinking"] == {"type": "disabled"}
    assert "reasoning_effort" not in body and "response_format" not in body
    assert body["temperature"] == 0.0
    system = body["messages"][0]
    assert system["role"] == "system" and system["content"] == SYSTEM + PLANNER_GUIDANCE
    assert "After an inspect, act on what the zoomed image showed" in system["content"]
    assert "Never repeat a command" in system["content"]
    assert body["messages"][-1]["content"][-1] == {"type": "text", "text": MSGS[-1].content}
    # Caller messages are copied, never mutated.
    assert MSGS[0].content == SYSTEM


def test_with_planner_guidance_adds_system_message_when_missing():
    msgs = [Message("user", "Task: open settings")]
    out = with_planner_guidance(msgs)
    assert out[0].role == "system" and out[0].content == PLANNER_GUIDANCE.strip()
    assert out[1] is msgs[0]
    # The original list is untouched.
    assert msgs == [Message("user", "Task: open settings")]


def test_with_planner_guidance_leaves_guide_mode_prompt_unchanged():
    guide = Message("system", "You are OpenSkydive in Guide mode: a patient teacher.\n")
    out = with_planner_guidance([guide, Message("user", "how do I change settings?")])
    assert out[0].content == guide.content


def test_preconnect_uses_origin_head_without_credentials(monkeypatch):
    seen = []

    def handler(request):
        seen.append(request)
        return httpx.Response(401, json={"error": "unauthorized"})

    c = httpx.AsyncClient(transport=httpx.MockTransport(handler))
    monkeypatch.setattr(_http, "client", lambda base_url="": c)
    try:
        assert asyncio.run(_http.preconnect("https://api.deepseek.com/chat")) is True
    finally:
        asyncio.run(c.aclose())
    assert len(seen) == 1
    req = seen[0]
    assert req.method == "HEAD" and str(req.url) == "https://api.deepseek.com/"
    assert "authorization" not in req.headers and req.content == b""


def test_preconnect_errors_are_nonfatal(monkeypatch):
    def boom(request):
        raise httpx.ConnectError("offline", request=request)

    c = httpx.AsyncClient(transport=httpx.MockTransport(boom))
    monkeypatch.setattr(_http, "client", lambda base_url="": c)
    try:
        assert asyncio.run(_http.preconnect("https://api.deepseek.com")) is False
    finally:
        asyncio.run(c.aclose())
    assert asyncio.run(_http.preconnect("not a url")) is False


def test_serve_warms_deepseek_connection_only_when_configured(monkeypatch):
    seen = []

    async def fake_preconnect(url):
        seen.append(url)
        return True

    monkeypatch.setattr(_http, "preconnect", fake_preconnect)
    monkeypatch.setenv("DEEPSEEK_API_KEY", "d")
    cfg = Config(provider="deepseek:deepseek-flash", base_urls={"deepseek": "https://api.deepseek.com"})
    assert asyncio.run(cli._warm_http_provider(cfg)) is True
    assert seen == ["https://api.deepseek.com"]

    other = Config(provider="fake:demo")
    assert asyncio.run(cli._warm_http_provider(other)) is False
    assert seen == ["https://api.deepseek.com"]

    monkeypatch.delenv("DEEPSEEK_API_KEY", raising=False)
    assert asyncio.run(cli._warm_http_provider(Config(provider="deepseek:deepseek-flash"))) is False
    assert seen == ["https://api.deepseek.com"]


def test_serve_warms_deepseek_connection_errors_are_nonfatal(monkeypatch):
    async def fail(url):
        raise RuntimeError("network down")

    monkeypatch.setattr(_http, "preconnect", fail)
    monkeypatch.setenv("DEEPSEEK_API_KEY", "d")
    cfg = Config(provider="deepseek:deepseek-flash", base_urls={"deepseek": "https://api.deepseek.com"})
    assert asyncio.run(cli._warm_http_provider(cfg)) is False


def test_start_warmups_preloads_local_stt(monkeypatch):
    calls = []
    monkeypatch.setattr(speech, "is_local", lambda spec: spec == "test:model")
    monkeypatch.setattr(speech, "preload", lambda spec: calls.append(spec) or True)
    cfg = Config(provider="fake:demo", stt="test:model")
    notes = cli.start_warmups(cfg)
    assert calls == ["test:model"]
    assert any("preloading speech-to-text test:model" in n for n in notes)

    notes = cli.start_warmups(Config(provider="fake:demo", stt="fake:text"))
    assert calls == ["test:model"] and notes == []


def test_start_warmups_swallows_preload_errors(monkeypatch):
    def fail(spec):
        raise OSError("cannot start thread")

    monkeypatch.setattr(speech, "is_local", lambda spec: spec == "test:model")
    monkeypatch.setattr(speech, "preload", fail)
    notes = cli.start_warmups(Config(provider="fake:demo", stt="test:model"))
    assert len(notes) == 1 and "warm-up skipped" in notes[0] and "cannot start thread" in notes[0]
