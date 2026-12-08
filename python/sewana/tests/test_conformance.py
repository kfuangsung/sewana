"""Every framework reproduces its golden streams exactly (after normalisation)."""

import json

import pytest

from sewana.testing.agents import BUILDERS, build
from sewana.testing.recorder import read_jsonl, record_scenario

from .conftest import GOLDEN, SCENARIOS

MODULES = {
    "langgraph": "ag_ui_langgraph",
    "deepagents": "deepagents",
    "pydantic_ai": "pydantic_ai",
    "crewai": "crewai",
    "llamaindex": "llama_index.protocols.ag_ui",
}

CASES = [
    (framework, path.stem)
    for path in sorted(SCENARIOS.glob("*.json"))
    for framework in json.loads(path.read_text(encoding="utf-8"))["frameworks"]
]


@pytest.mark.parametrize(("framework", "name"), CASES, ids=[f"{f}-{n}" for f, n in CASES])
async def test_matches_golden(framework, name, scenario):
    if framework not in BUILDERS:
        pytest.skip(f"no {framework} builder")
    pytest.importorskip(MODULES.get(framework, framework))
    golden = GOLDEN / framework / f"{name}.jsonl"
    assert golden.exists(), f"missing golden {golden}; run scripts/record_golden.py"
    events = await record_scenario(build(framework, scenario(name)), scenario(name))
    assert events == read_jsonl(golden)


@pytest.mark.parametrize(("framework", "name"), CASES, ids=[f"{f}-{n}" for f, n in CASES])
def test_golden_is_well_formed(framework, name):
    golden = GOLDEN / framework / f"{name}.jsonl"
    if not golden.exists():
        pytest.skip("not recorded")
    events = read_jsonl(golden)
    assert events[0]["type"] == "RUN_STARTED"
    assert events[-1]["type"] in ("RUN_FINISHED", "RUN_ERROR")
    assert not any(e["type"] == "RUN_ERROR" for e in events), "goldens record successful runs"
