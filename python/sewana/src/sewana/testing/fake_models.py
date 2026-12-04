"""Scripted, deterministic chat models: free and repeatable runs in CI.

A *script* is a list of model turns, consumed in order (and cycled when it runs out):

    [
        {"tool_calls": [{"name": "get_weather", "args": {"city": "Bangkok"}}]},
        {"text": "It is sunny and 32°C in Bangkok."},
    ]

A turn may hold ``text``, ``tool_calls``, or both. Text streams word by word so
clients see real TEXT_MESSAGE_CONTENT deltas; tool-call arguments stream in two
chunks so clients see real TOOL_CALL_ARGS deltas.
"""

from __future__ import annotations

import itertools
import json
import re
import threading
from collections.abc import Iterator
from dataclasses import dataclass, field
from typing import Any

Turn = dict[str, Any]


@dataclass
class Script:
    """A thread-safe cursor over scripted turns, shared by every call of one fake model."""

    turns: list[Turn]
    cycle: bool = True
    _index: int = field(default=0, init=False)
    _call_ids: Iterator[int] = field(default_factory=lambda: itertools.count(1), init=False)
    _lock: threading.Lock = field(default_factory=threading.Lock, init=False)

    def next_turn(self) -> Turn:
        with self._lock:
            if self._index >= len(self.turns):
                if not self.cycle or not self.turns:
                    raise RuntimeError(f"fake model script exhausted after {self._index} turns")
                self._index = 0
            turn = self.turns[self._index]
            self._index += 1
            return turn

    def next_call_id(self) -> str:
        with self._lock:
            return f"call_{next(self._call_ids)}"

    def reset(self) -> None:
        with self._lock:
            self._index = 0
            self._call_ids = itertools.count(1)


def text_chunks(text: str) -> list[str]:
    """Split text into word-sized deltas that concatenate back to the original."""
    return re.findall(r"\S+\s*|\s+", text) or [text]


def arg_chunks(args: dict[str, Any]) -> list[str]:
    raw = json.dumps(args, ensure_ascii=False)
    middle = max(1, len(raw) // 2)
    return [raw[:middle], raw[middle:]] if len(raw) > 1 else [raw]


# --------------------------------------------------------------------------- LangChain


def fake_chat_model(turns: list[Turn] | Script, *, cycle: bool = True) -> Any:
    """A LangChain ``BaseChatModel`` that replays ``turns``; works with ``create_agent``."""
    from langchain_core.language_models.chat_models import BaseChatModel
    from langchain_core.messages import AIMessage, AIMessageChunk
    from langchain_core.outputs import ChatGeneration, ChatGenerationChunk, ChatResult

    script = turns if isinstance(turns, Script) else Script(list(turns), cycle=cycle)

    class ScriptedChatModel(BaseChatModel):
        """Replays a fixed script; ``bind_tools`` is accepted and ignored."""

        @property
        def _llm_type(self) -> str:
            return "sewana-scripted"

        def bind_tools(self, tools: Any, **kwargs: Any) -> Any:
            return self

        def _turn(self) -> tuple[str, list[dict[str, Any]]]:
            turn = script.next_turn()
            calls = [
                {
                    "name": c["name"],
                    "args": c.get("args", {}),
                    "id": c.get("id") or script.next_call_id(),
                }
                for c in turn.get("tool_calls", [])
            ]
            return turn.get("text", ""), calls

        def _generate(self, messages, stop=None, run_manager=None, **kwargs):  # type: ignore[override]
            text, calls = self._turn()
            message = AIMessage(
                content=text, tool_calls=[{**c, "type": "tool_call"} for c in calls]
            )
            return ChatResult(generations=[ChatGeneration(message=message)])

        def _stream(self, messages, stop=None, run_manager=None, **kwargs):  # type: ignore[override]
            text, calls = self._turn()
            for delta in text_chunks(text) if text else []:
                chunk = ChatGenerationChunk(message=AIMessageChunk(content=delta))
                if run_manager:
                    run_manager.on_llm_new_token(delta, chunk=chunk)
                yield chunk
            for index, call in enumerate(calls):
                # Like real providers: the first chunk names the call, later chunks carry args.
                pieces = [(call["name"], call["id"], "")] + [
                    (None, None, piece) for piece in arg_chunks(call["args"])
                ]
                for name, call_id, piece in pieces:
                    tool_chunk = {
                        "name": name,
                        "args": piece,
                        "id": call_id,
                        "index": index,
                        "type": "tool_call_chunk",
                    }
                    chunk = ChatGenerationChunk(
                        message=AIMessageChunk(content="", tool_call_chunks=[tool_chunk])
                    )
                    if run_manager:
                        run_manager.on_llm_new_token("", chunk=chunk)
                    yield chunk
            # Close the message so the chunk merges carry a final response_metadata entry.
            yield ChatGenerationChunk(message=AIMessageChunk(content="", chunk_position="last"))

    return ScriptedChatModel()


# --------------------------------------------------------------------------- PydanticAI


def fake_pydantic_model(turns: list[Turn] | Script, *, cycle: bool = True) -> Any:
    """A PydanticAI ``FunctionModel`` that replays ``turns`` with real streaming."""
    from pydantic_ai.messages import ModelResponse, TextPart, ToolCallPart
    from pydantic_ai.models.function import AgentInfo, DeltaToolCall, FunctionModel

    script = turns if isinstance(turns, Script) else Script(list(turns), cycle=cycle)

    def _calls(turn: Turn) -> list[tuple[str, dict[str, Any], str]]:
        return [
            (c["name"], c.get("args", {}), c.get("id") or script.next_call_id())
            for c in turn.get("tool_calls", [])
        ]

    def respond(messages: list[Any], info: AgentInfo) -> ModelResponse:
        turn = script.next_turn()
        parts: list[Any] = []
        if turn.get("text"):
            parts.append(TextPart(turn["text"]))
        parts += [ToolCallPart(name, args, tool_call_id=cid) for name, args, cid in _calls(turn)]
        return ModelResponse(parts=parts)

    async def stream(messages: list[Any], info: AgentInfo):
        turn = script.next_turn()
        text = turn.get("text", "")
        for delta in text_chunks(text) if text else []:
            yield delta
        for index, (name, args, cid) in enumerate(_calls(turn)):
            yield {index: DeltaToolCall(name=name, tool_call_id=cid)}
            for piece in arg_chunks(args):
                yield {index: DeltaToolCall(json_args=piece)}

    return FunctionModel(respond, stream_function=stream, model_name="sewana-scripted")


# --------------------------------------------------------------------------- LlamaIndex


def fake_llamaindex_llm(turns: list[Turn] | Script, *, cycle: bool = True) -> Any:
    """A LlamaIndex ``FunctionCallingLLM`` that replays ``turns`` with streaming."""
    from llama_index.core.base.llms.types import (
        ChatMessage,
        ChatResponse,
        CompletionResponse,
        LLMMetadata,
        MessageRole,
    )
    from llama_index.core.llms.function_calling import FunctionCallingLLM
    from llama_index.core.llms.llm import ToolSelection

    script = turns if isinstance(turns, Script) else Script(list(turns), cycle=cycle)

    def _calls(turn: Turn) -> list[dict[str, Any]]:
        return [
            {
                "id": c.get("id") or script.next_call_id(),
                "name": c["name"],
                "args": c.get("args", {}),
            }
            for c in turn.get("tool_calls", [])
        ]

    class ScriptedLlamaIndexLLM(FunctionCallingLLM):
        @property
        def metadata(self) -> LLMMetadata:
            return LLMMetadata(
                model_name="sewana-scripted", is_chat_model=True, is_function_calling_model=True
            )

        def _prepare_chat_with_tools(self, tools, user_msg=None, chat_history=None, **kwargs):
            return {"messages": list(chat_history or []), "tools": tools}

        def get_tool_calls_from_response(self, response, error_on_no_tool_call=True, **kwargs):
            calls = response.message.additional_kwargs.get("sewana_tool_calls", [])
            if not calls and error_on_no_tool_call:
                raise ValueError("expected tool calls")
            return [
                ToolSelection(tool_id=c["id"], tool_name=c["name"], tool_kwargs=c["args"])
                for c in calls
            ]

        def _final(self, turn: Turn, calls: list[dict[str, Any]]) -> ChatMessage:
            return ChatMessage(
                role=MessageRole.ASSISTANT,
                content=turn.get("text", ""),
                additional_kwargs={"sewana_tool_calls": calls} if calls else {},
            )

        def chat(self, messages, **kwargs):
            turn = script.next_turn()
            return ChatResponse(message=self._final(turn, _calls(turn)))

        async def achat(self, messages, **kwargs):
            return self.chat(messages, **kwargs)

        def stream_chat(self, messages, **kwargs):
            turn = script.next_turn()
            calls = _calls(turn)
            text = turn.get("text", "")

            def gen():
                sofar = ""
                for delta in text_chunks(text) if text else []:
                    sofar += delta
                    yield ChatResponse(
                        message=ChatMessage(role=MessageRole.ASSISTANT, content=sofar), delta=delta
                    )
                yield ChatResponse(message=self._final(turn, calls), delta="")

            return gen()

        async def astream_chat(self, messages, **kwargs):
            sync = self.stream_chat(messages, **kwargs)

            async def agen():
                for item in sync:
                    yield item

            return agen()

        def complete(self, prompt, formatted=False, **kwargs):
            return CompletionResponse(text=script.next_turn().get("text", ""))

        async def acomplete(self, prompt, formatted=False, **kwargs):
            return self.complete(prompt, formatted, **kwargs)

        def stream_complete(self, prompt, formatted=False, **kwargs):
            response = self.complete(prompt, formatted, **kwargs)

            def gen():
                yield CompletionResponse(text=response.text, delta=response.text)

            return gen()

        async def astream_complete(self, prompt, formatted=False, **kwargs):
            sync = self.stream_complete(prompt, formatted, **kwargs)

            async def agen():
                for item in sync:
                    yield item

            return agen()

    return ScriptedLlamaIndexLLM()


# --------------------------------------------------------------------------- CrewAI / LiteLLM


def litellm_mock_response(turn: Turn, script: Script) -> Any:
    """A ``mock_response`` for ``litellm.acompletion`` that replays one turn (stream-capable)."""
    calls = turn.get("tool_calls", [])
    if not calls:
        return turn.get("text", "")
    from litellm import ModelResponse

    return ModelResponse(
        choices=[
            {
                "message": {
                    "role": "assistant",
                    "content": turn.get("text") or None,
                    "tool_calls": [
                        {
                            "id": c.get("id") or script.next_call_id(),
                            "type": "function",
                            "function": {
                                "name": c["name"],
                                "arguments": json.dumps(c.get("args", {})),
                            },
                        }
                        for c in calls
                    ],
                }
            }
        ]
    )
