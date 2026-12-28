# PydanticAI

```python
from pydantic_ai import Agent
import sewana

agent = Agent("anthropic:claude-sonnet-5-5")
sewana.serve(agent)
```

- Agents with `StateDeps` need a way to build their deps per run:
  `sewana.serve(sewana.adapt(agent, deps_factory=lambda: StateDeps(MyState())))`.
  Returning state with `ToolReturn(metadata=[StateSnapshotEvent(...)])` updates the
  **State** panel.
- Approvals: mark a tool `requires_approval=True` and allow deferred output
  (`output_type=[str, DeferredToolRequests]`). Approve sends `{"approved": true}`.
- Token use is reported after each run, with the provider and model. If people you don't want to
  tell that connect to the agent, turn it off: `sewana.adapt(agent, include_usage=False)`.

Example: [`examples/pydantic_ai_tools`](https://github.com/kfuangsung/sewana/tree/main/examples/pydantic_ai_tools).
