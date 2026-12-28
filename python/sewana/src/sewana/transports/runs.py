"""One agent run, decoupled from the connection that watches it."""

from __future__ import annotations

import asyncio
import logging
from collections import deque
from collections.abc import AsyncIterator

from ag_ui.core import BaseEvent

from sewana.transports import encode_json

log = logging.getLogger("sewana")

#: Seconds of silence before a keep-alive. Proxies commonly cut idle streams after 60.
KEEP_ALIVE_SECONDS = 15.0


class LiveRun:
    """Drives ``events`` in one task and buffers them until a follower has read them.

    The agent stays in a single task throughout: adapters may hold cancel scopes open
    across events, and those must be left by the task that entered them.
    """

    def __init__(self, events: AsyncIterator[BaseEvent]) -> None:
        self._frames: deque[str] = deque()
        self._first = 0  # how many frames have been dropped from the front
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

    async def follow(self, keep_alive: float | None = None) -> AsyncIterator[str | None]:
        """Each event as JSON, in order; ``None`` whenever ``keep_alive`` seconds pass quietly."""
        keep_alive = KEEP_ALIVE_SECONDS if keep_alive is None else keep_alive
        position = self._first
        while True:
            changed = self._changed  # taken before reading, so no event can slip between
            while position < self._first + len(self._frames):
                frame = self._frames[position - self._first]
                position += 1
                yield frame
                while self._first < position:
                    self._frames.popleft()
                    self._first += 1
            if self._done:
                return
            try:
                await asyncio.wait_for(changed.wait(), keep_alive)
            except TimeoutError:
                yield None
