"""Sewana: serve any AG-UI agent to the Sewana desktop client with one call.

```python
from sewana import serve

serve(agent)                     # HTTP + SSE on 127.0.0.1:8000
serve(agent, transport="stdio")  # for an app that launches the agent itself
```

`serve` detects the framework (LangGraph, Deep Agents, PydanticAI, CrewAI, LlamaIndex) and
wraps its official AG-UI adapter. `adapt` returns that adapter without serving it, and
`sewana.transports.http.create_app` mounts it in your own FastAPI app. Scripted models for
offline tests live in `sewana.testing.fake_models`.
"""

from sewana.adapters import AgentAdapter
from sewana.detect import adapt
from sewana.serve import serve

__version__ = "0.1.0"

__all__ = ["AgentAdapter", "__version__", "adapt", "serve"]
