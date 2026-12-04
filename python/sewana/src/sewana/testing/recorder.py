"""Record AG-UI streams and normalise them into golden files.

Normalisation makes a stream deterministic so it can be diffed and shared with
the Rust test suite:

* ``timestamp`` and ``rawEvent`` are dropped;
* every id (``threadId``, ``runId``, ``messageId``, ``toolCallId``, ``id``, ...) is
  replaced by a stable placeholder such as ``msg-1`` or ``call-2``, numbered by
  first appearance, so the same raw id always maps to the same placeholder.
"""

from __future__ import annotations

import json
import uuid
from dataclasses import dataclass, field
from pathlib import Path
from typing import Any

from ag_ui.core import BaseEvent, RunAgentInput

from sewana.adapters import AgentAdapter
from sewana.transports import guarded_run

DROPPED_KEYS = {
    "timestamp",
    "rawEvent",
    # wall-clock fields inside framework state (Deep Agents file entries)
    "created_at",
    "modified_at",
    # LangGraph checkpoint namespaces embed a random task id
    "checkpoint_ns",
}

# key -> placeholder prefix
ID_KEYS = {
    "threadId": "thread",
    "runId": "run",
    "parentRunId": "run",
    "messageId": "msg",
    "parentMessageId": "msg",
    "toolCallId": "call",
    "parentToolCallId": "call",
    "subagentRunId": "sub",
    "parentSubagentRunId": "sub",
    "interruptId": "int",
    "entityId": "entity",
    "pendingToolCallIds": "call",
    "interruptIds": "int",
    "tool_call_id": "call",  # LangChain messages inside state snapshots
}
# ``id`` takes its prefix from the list it lives in
CONTAINER_PREFIX = {"messages": "msg", "toolCalls": "call", "interrupts": "int"}


@dataclass
class Normalizer:
    """Stateful: one instance per thread, so ids line up across the runs of a scenario."""

    mapping: dict[str, str] = field(default_factory=dict)
    counters: dict[str, int] = field(default_factory=dict)

    def placeholder(self, raw: str, prefix: str) -> str:
        if raw in self.mapping:
            return self.mapping[raw]
        if raw in self.mapping.values():  # already normalised (e.g. ids from a scenario file)
            return raw
        self.counters[prefix] = self.counters.get(prefix, 0) + 1
        self.mapping[raw] = f"{prefix}-{self.counters[prefix]}"
        return self.mapping[raw]

    def __call__(self, value: Any, *, container: str | None = None) -> Any:
        if isinstance(value, list):
            return [self(v, container=container) for v in value]
        if not isinstance(value, dict):
            return value
        out: dict[str, Any] = {}
        for key, item in value.items():
            if key in DROPPED_KEYS:
                continue
            if key in ID_KEYS and isinstance(item, str):
                out[key] = self.placeholder(item, ID_KEYS[key])
            elif key in ID_KEYS and isinstance(item, list):
                out[key] = [
                    self.placeholder(v, ID_KEYS[key]) if isinstance(v, str) else v for v in item
                ]
            elif key == "id" and isinstance(item, str):
                out[key] = self.placeholder(item, CONTAINER_PREFIX.get(container or "", "id"))
            else:
                out[key] = self(item, container=key)
        return out


def event_to_dict(event: BaseEvent) -> dict[str, Any]:
    return json.loads(event.model_dump_json(by_alias=True, exclude_none=True))


async def record_run(adapter: AgentAdapter, run_input: RunAgentInput) -> list[dict[str, Any]]:
    """Run once and return the raw (un-normalised) events as JSON dicts."""
    return [event_to_dict(e) async for e in guarded_run(adapter, run_input)]


def _messages_after(
    events: list[dict[str, Any]], before: list[dict[str, Any]]
) -> list[dict[str, Any]]:
    """The conversation a client holds after a run: the last snapshot, else rebuilt from events.

    The rebuild mirrors what the Rust store does: text messages, tool calls attached to their
    parent assistant message, and tool results as tool messages. Subagent traffic is excluded:
    it belongs to the subagent, not to the parent conversation.
    """
    snapshots = [e["messages"] for e in events if e.get("type") == "MESSAGES_SNAPSHOT"]
    if snapshots:
        return snapshots[-1]
    messages = [dict(m) for m in before]
    by_id = {m["id"]: m for m in messages}
    calls: dict[str, dict[str, Any]] = {}

    def assistant(mid: str) -> dict[str, Any]:
        if mid not in by_id:
            by_id[mid] = {"id": mid, "role": "assistant", "content": ""}
            messages.append(by_id[mid])
        return by_id[mid]

    for e in events:
        if e.get("subagentRunId"):
            continue
        kind = e.get("type")
        if kind == "TEXT_MESSAGE_START":
            assistant(e["messageId"])
        elif kind == "TEXT_MESSAGE_CONTENT":
            msg = assistant(e["messageId"])
            msg["content"] = (msg.get("content") or "") + e["delta"]
        elif kind == "TOOL_CALL_START":
            parent = assistant(e.get("parentMessageId") or f"tool-parent-{e['toolCallId']}")
            call = calls.get(e["toolCallId"])
            if call is None:
                call = {
                    "id": e["toolCallId"],
                    "type": "function",
                    "function": {"name": e["toolCallName"], "arguments": ""},
                }
                calls[e["toolCallId"]] = call
                parent.setdefault("toolCalls", []).append(call)
        elif kind == "TOOL_CALL_ARGS" and e["toolCallId"] in calls:
            calls[e["toolCallId"]]["function"]["arguments"] += e["delta"]
        elif kind == "TOOL_CALL_RESULT":
            tool_msg = {
                "id": e["messageId"],
                "role": "tool",
                "toolCallId": e["toolCallId"],
                "content": e["content"],
            }
            by_id[tool_msg["id"]] = tool_msg
            messages.append(tool_msg)
    for m in messages:  # assistant messages that only carried tool calls have no text
        if m.get("role") == "assistant" and m.get("toolCalls") and not m.get("content"):
            m.pop("content", None)
    return messages


def _interrupt_ids(events: list[dict[str, Any]]) -> list[str]:
    for e in reversed(events):
        if e.get("type") == "RUN_FINISHED":
            outcome = e.get("outcome") or {}
            if outcome.get("type") == "interrupt":
                return [i["id"] for i in outcome.get("interrupts", [])]
    return []


async def record_scenario(adapter: AgentAdapter, scenario: dict[str, Any]) -> list[dict[str, Any]]:
    """Run every leg of a scenario on one thread; return the normalised event stream."""
    thread_id = f"thread-{uuid.uuid4()}"
    normalize = Normalizer()
    normalize.placeholder(thread_id, "thread")
    events_all: list[dict[str, Any]] = []
    messages: list[dict[str, Any]] = []
    state: Any = None
    for n, leg in enumerate(scenario["legs"]):
        base = dict(leg.get("input", {}))
        if n > 0:
            base.setdefault("messages", messages)
            if state is not None:
                base.setdefault("state", state)
        if "resume" in leg:
            ids = _interrupt_ids(events_all)
            if not ids:
                raise AssertionError(f"{scenario['name']}: leg {n + 1} resumes, but no interrupt")
            base["resume"] = [{"interruptId": i, **leg["resume"]} for i in ids]
        payload = {
            "threadId": thread_id,
            "runId": f"run-{uuid.uuid4()}",
            "state": {},
            "tools": [],
            "context": [],
            "forwardedProps": {},
            **base,
        }
        # Deep copy: frameworks may mutate the input in place (LangGraph turns state messages
        # into LangChain objects), and the previous leg's events share these dicts.
        payload = json.loads(json.dumps(payload))
        raw = await record_run(adapter, RunAgentInput.model_validate(payload))
        events_all.extend(raw)
        messages = _messages_after(raw, payload["messages"])
        snapshots = [e["snapshot"] for e in raw if e.get("type") == "STATE_SNAPSHOT"]
        state = snapshots[-1] if snapshots else payload.get("state")
    return [normalize(e) for e in events_all]


def write_jsonl(path: Path, events: list[dict[str, Any]]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    with path.open("w", encoding="utf-8") as f:
        for e in events:
            f.write(json.dumps(e, ensure_ascii=False, sort_keys=True) + "\n")


def read_jsonl(path: Path) -> list[dict[str, Any]]:
    return [json.loads(line) for line in path.read_text(encoding="utf-8").splitlines() if line]
