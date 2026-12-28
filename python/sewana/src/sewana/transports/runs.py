"""Agent runs, decoupled from the connections that watch them.

A client that asks for a resumable run may lose its connection and pick the run up where it
left off (see :class:`RunHub`). For any other client, hanging up cancels the run.
"""

from __future__ import annotations

import asyncio
import logging
import uuid
import weakref
from collections import deque
from collections.abc import AsyncIterator, Callable

from ag_ui.core import BaseEvent

from sewana.transports import encode_json

log = logging.getLogger("sewana")

#: Seconds of silence before a keep-alive. Proxies commonly cut idle streams after 60.
KEEP_ALIVE_SECONDS = 15.0
#: How long a resumable run waits for its client to come back before it is dropped.
RESUME_WINDOW_SECONDS = 120.0
#: Events already sent are kept for resuming up to this size per run, oldest dropped first.
MAX_REPLAY_BYTES = 16 * 1024 * 1024
#: How long agents may take to clean up when the server shuts down.
CLEANUP_SECONDS = 3.0


class LiveRun:
    """Drives ``events`` in one task and buffers them for whoever follows the run.

    The agent stays in a single task throughout: adapters may hold cancel scopes open
    across events, and those must be left by the task that entered them.

    Events are numbered from 1. Up to ``replay_bytes`` of events that were already sent stay
    available to a later :meth:`follow`.
    """

    def __init__(self, events: AsyncIterator[BaseEvent], *, replay_bytes: int = 0) -> None:
        self.id = uuid.uuid4().hex
        self._frames: deque[str] = deque()
        self._dropped = 0  # events no longer in _frames
        self._sent = 0  # the highest event number a follower has taken
        self._sent_bytes = 0  # size of the sent events still in _frames
        self._replay_bytes = replay_bytes
        self._done = False
        self._changed = asyncio.Event()
        self._task = asyncio.create_task(self._drive(events))

    async def _drive(self, events: AsyncIterator[BaseEvent]) -> None:
        try:
            async for event in events:
                self._frames.append(encode_json(event))
                self._wake()
        except Exception:
            log.exception("could not send the agent's events")
        finally:
            self._done = True
            self._wake()

    def _wake(self) -> None:
        changed, self._changed = self._changed, asyncio.Event()
        changed.set()

    def cancel(self) -> None:
        """Stop the agent. Does nothing once the run has ended."""
        self._task.cancel()

    async def stop(self) -> None:
        """Stop the agent and wait until it has cleaned up."""
        self._task.cancel()
        await asyncio.wait({self._task})

    def can_follow(self, after: int) -> bool:
        """Whether every event after number ``after`` is still here (or yet to come)."""
        return self._dropped <= after <= self._dropped + len(self._frames)

    async def follow(self, after: int = 0) -> AsyncIterator[tuple[int, str] | None]:
        """``(number, event JSON)`` for each event after ``after``, in order, until the run ends.

        Yields ``None`` whenever :data:`KEEP_ALIVE_SECONDS` pass quietly.
        """
        while True:
            changed = self._changed  # taken before reading, so no event can slip between
            while after < self._dropped + len(self._frames):
                if after < self._dropped:
                    return  # another follower read ahead and the events are gone
                frame = self._frames[after - self._dropped]
                after += 1
                yield after, frame
                self._mark_sent(after)
            if self._done:
                return
            try:
                await asyncio.wait_for(changed.wait(), KEEP_ALIVE_SECONDS)
            except TimeoutError:
                yield None

    def _mark_sent(self, number: int) -> None:
        if number <= self._sent:
            return
        self._sent_bytes += len(self._frames[number - 1 - self._dropped])
        self._sent = number
        while self._sent_bytes > self._replay_bytes:
            self._sent_bytes -= len(self._frames.popleft())
            self._dropped += 1


class RunHub:
    """The runs of one server process.

    A resumable run is dropped, and stopped if it is still going, once nobody has followed it for
    :data:`RESUME_WINDOW_SECONDS`.
    """

    def __init__(self) -> None:
        self._live: weakref.WeakSet[LiveRun] = weakref.WeakSet()
        self._runs: dict[str, LiveRun] = {}  # the resumable ones
        self._followers: dict[str, int] = {}
        self._expiry: dict[str, asyncio.TimerHandle] = {}

    def start(self, events: AsyncIterator[BaseEvent], *, resumable: bool) -> LiveRun:
        run = LiveRun(events, replay_bytes=MAX_REPLAY_BYTES if resumable else 0)
        self._live.add(run)
        if not resumable:
            return run
        self._runs[run.id] = run
        self._followers[run.id] = 0
        return run

    def get(self, run_id: str) -> LiveRun | None:
        return self._runs.get(run_id)

    def attach(self, run: LiveRun) -> Callable[[], None]:
        """Count a follower in; call the result when it leaves."""
        self._followers[run.id] += 1
        if timer := self._expiry.pop(run.id, None):
            timer.cancel()

        def leave() -> None:
            if run.id not in self._runs:
                return
            self._followers[run.id] -= 1
            if self._followers[run.id] == 0:
                loop = asyncio.get_running_loop()
                self._expiry[run.id] = loop.call_later(RESUME_WINDOW_SECONDS, self.drop, run.id)

        return leave

    def drop(self, run_id: str) -> None:
        """Forget a run, stopping it if it is still going."""
        if timer := self._expiry.pop(run_id, None):
            timer.cancel()
        self._followers.pop(run_id, None)
        if run := self._runs.pop(run_id, None):
            run.cancel()

    async def close(self) -> None:
        """Stop every run, giving agents a moment to clean up. For server shutdown."""
        for run_id in list(self._runs):
            self.drop(run_id)
        if stops := [asyncio.create_task(run.stop()) for run in self._live]:
            await asyncio.wait(stops, timeout=CLEANUP_SECONDS)
