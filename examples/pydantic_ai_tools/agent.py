"""A PydanticAI agent with shared state and an approval-gated tool, served to Sewana.

    uv run sewana serve agent.py:agent

* ``add_item`` updates the shared shopping list (shown in Sewana's State panel).
* ``clear_list`` needs your approval before it runs (human in the loop).

Set SEWANA_MODEL to a PydanticAI model string (e.g. "anthropic:claude-sonnet-5-5") for a
real model; without it a scripted fake model answers.
"""

import os

from ag_ui.core import StateSnapshotEvent
from pydantic import BaseModel
from pydantic_ai import Agent, DeferredToolRequests, RunContext, ToolReturn
from pydantic_ai.ui import StateDeps

import sewana


class ShoppingList(BaseModel):
    items: list[str] = []


def make_model():
    name = os.environ.get("SEWANA_MODEL")
    if name:
        return name
    from sewana.testing.fake_models import fake_pydantic_model

    return fake_pydantic_model(
        [
            {"tool_calls": [{"name": "add_item", "args": {"item": "mango"}}]},
            {"text": "Added **mango** to your list."},
            {"tool_calls": [{"name": "clear_list", "args": {}}]},
            {"text": "Your list is empty now."},
        ]
    )


shopping = Agent(
    make_model(),
    name="shopping",
    deps_type=StateDeps[ShoppingList],
    output_type=[str, DeferredToolRequests],
    instructions="You manage the user's shopping list. Be brief.",
)


@shopping.tool
def add_item(ctx: RunContext[StateDeps[ShoppingList]], item: str) -> ToolReturn:
    """Add an item to the shopping list."""
    ctx.deps.state.items.append(item)
    return ToolReturn(
        return_value=f"Added {item}.",
        metadata=[StateSnapshotEvent(snapshot=ctx.deps.state.model_dump())],
    )


@shopping.tool(requires_approval=True)
def clear_list(ctx: RunContext[StateDeps[ShoppingList]]) -> ToolReturn:
    """Remove every item from the shopping list. Needs the user's approval."""
    ctx.deps.state.items.clear()
    return ToolReturn(
        return_value="Cleared.",
        metadata=[StateSnapshotEvent(snapshot=ctx.deps.state.model_dump())],
    )


# serve() needs per-run deps, so export an adapter rather than the bare agent.
agent = sewana.adapt(shopping, deps_factory=lambda: StateDeps(ShoppingList()))

if __name__ == "__main__":
    sewana.serve(agent)
