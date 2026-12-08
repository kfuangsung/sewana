"""A LlamaIndex retrieval agent over a few local notes, served to Sewana.

    uv run sewana serve agent.py:workflow         # HTTP on 127.0.0.1:8000

Uses AGUIChatWorkflow from llama-index-protocols-ag-ui with one backend tool,
`search_notes`, that ranks the notes in ./notes by keyword overlap (no embeddings,
so it runs offline). Set SEWANA_MODEL=anthropic:<model> or openai:<model> to use a real
model (install llama-index-llms-anthropic or llama-index-llms-openai first); without it
a scripted model answers.
"""

import os
import re
from pathlib import Path

from llama_index.protocols.ag_ui.agent import AGUIChatWorkflow

from sewana.testing.fake_models import fake_llamaindex_llm

NOTES = Path(__file__).parent / "notes"


def _words(text: str) -> set[str]:
    return set(re.findall(r"[a-z0-9]+", text.lower()))


def search_notes(query: str) -> str:
    """Search the local notes and return the best-matching passages with their file names."""
    query_words = _words(query)
    scored = []
    for path in sorted(NOTES.glob("*.md")):
        for passage in path.read_text(encoding="utf-8").split("\n\n"):
            score = len(query_words & _words(passage))
            if score:
                scored.append((score, path.name, passage.strip()))
    scored.sort(key=lambda item: -item[0])
    if not scored:
        return "No matching notes."
    return "\n\n".join(f"[{name}] {passage}" for _, name, passage in scored[:3])


def make_llm():
    name = os.environ.get("SEWANA_MODEL")
    if not name:
        return fake_llamaindex_llm(
            [
                {"tool_calls": [{"name": "search_notes", "args": {"query": "release checklist"}}]},
                {
                    "text": "From `release.md`, the release checklist is:\n\n"
                    "- bump the version in `Cargo.toml` and `pyproject.toml`\n"
                    "- update `CHANGELOG.md`\n"
                    "- tag the release and let CI build the installers"
                },
            ]
        )
    provider, _, model = name.partition(":")
    if provider == "anthropic":
        from llama_index.llms.anthropic import Anthropic

        return Anthropic(model=model)
    if provider == "openai":
        from llama_index.llms.openai import OpenAI

        return OpenAI(model=model)
    raise SystemExit(f"unsupported SEWANA_MODEL provider {provider!r} (use anthropic: or openai:)")


workflow = AGUIChatWorkflow(
    llm=make_llm(),
    backend_tools=[search_notes],
    system_prompt="Answer from the user's notes. Always search them first and cite the file.",
    timeout=120,
)

if __name__ == "__main__":
    import sewana

    sewana.serve(workflow)
