"""Framework adapters.

Each module wraps one framework's official AG-UI integration behind the small
:class:`AgentAdapter` interface. Modules are imported lazily by
:mod:`sewana.detect`, so a missing optional extra never breaks the others.
"""

from __future__ import annotations

from collections.abc import AsyncIterator
from typing import TYPE_CHECKING, Protocol, runtime_checkable

if TYPE_CHECKING:
    from ag_ui.core import BaseEvent, RunAgentInput


@runtime_checkable
class AgentAdapter(Protocol):
    """A framework agent that turns one ``RunAgentInput`` into a stream of AG-UI events."""

    #: Short framework id, e.g. ``"langgraph"``; reported by ``GET /info``.
    framework: str
    #: Human-readable agent name shown in the client.
    name: str

    def run(self, run_input: RunAgentInput) -> AsyncIterator[BaseEvent]:
        """Run the agent once and yield AG-UI events, ending with RUN_FINISHED or RUN_ERROR."""
        ...


class MissingExtraError(ImportError):
    """Raised when an agent's framework is detected but its sewana extra is not installed."""

    def __init__(self, framework: str, extra: str, cause: BaseException) -> None:
        super().__init__(
            f"{framework} agent detected, but its AG-UI adapter is not installed. "
            f'Install it with: pip install "sewana[{extra}]"  ({cause})'
        )
        self.framework = framework
        self.extra = extra
