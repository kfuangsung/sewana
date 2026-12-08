"""Sewana: serve any AG-UI agent to the Sewana desktop client with one call.

from sewana import serve
serve(agent)            # HTTP + SSE on 127.0.0.1:8000
serve(agent, transport="stdio")
"""

from sewana.adapters import AgentAdapter
from sewana.detect import adapt
from sewana.serve import serve

__version__ = "0.1.0"

__all__ = ["AgentAdapter", "__version__", "adapt", "serve"]
