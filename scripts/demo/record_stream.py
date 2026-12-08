"""Record one run of an example agent as AG-UI JSON lines (for the README demo GIF).

    uv run --project examples/deep_agent_research python scripts/demo/record_stream.py \
        examples/deep_agent_research/agent.py:graph "Research Bangkok's canals" out.jsonl
"""

import asyncio
import json
import runpy
import sys
from pathlib import Path

from ag_ui.core import RunAgentInput

from sewana import adapt
from sewana.transports import encode_json, guarded_run


async def main(target: str, message: str, out: Path) -> None:
    path, _, name = target.rpartition(":")
    agent = runpy.run_path(path)[name]
    run_input = RunAgentInput.model_validate(
        {
            "threadId": "demo-thread",
            "runId": "demo-run",
            "state": {},
            "messages": [{"id": "demo-user", "role": "user", "content": message}],
            "tools": [],
            "context": [],
            "forwardedProps": {},
        }
    )
    lines = [encode_json(e) async for e in guarded_run(adapt(agent), run_input)]
    out.parent.mkdir(parents=True, exist_ok=True)
    out.write_text("\n".join(lines) + "\n")
    types = [json.loads(line)["type"] for line in lines]
    print(f"{len(lines)} events, ends with {types[-1]}", file=sys.stderr)


if __name__ == "__main__":
    asyncio.run(main(sys.argv[1], sys.argv[2], Path(sys.argv[3])))
