#!/usr/bin/env python3
"""Record golden AG-UI streams: one JSONL per framework x scenario.

    uv run --project python/sewana --all-extras python scripts/record_golden.py
    uv run --project python/sewana python scripts/record_golden.py --framework langgraph --scenario chat
    uv run --project python/sewana python scripts/record_golden.py --check   # fail on drift, write nothing

Golden files are reviewed like code: a diff in a stream is a behaviour change.
"""

from __future__ import annotations

import argparse
import asyncio
import json
import os
import sys
from pathlib import Path

# Recording must not phone home: CrewAI sends OpenTelemetry telemetry by default.
os.environ.setdefault("CREWAI_DISABLE_TELEMETRY", "true")
os.environ.setdefault("OTEL_SDK_DISABLED", "true")
os.environ.setdefault("PYDANTIC_AI_NO_BANNER", "1")

ROOT = Path(__file__).resolve().parent.parent
SCENARIOS = ROOT / "conformance" / "scenarios"
GOLDEN = ROOT / "conformance" / "golden"


def load_scenarios() -> list[dict]:
    return [json.loads(p.read_text(encoding="utf-8")) for p in sorted(SCENARIOS.glob("*.json"))]


async def main() -> int:
    from sewana.testing.agents import BUILDERS, build
    from sewana.testing.recorder import read_jsonl, record_scenario, write_jsonl

    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawTextHelpFormatter
    )
    parser.add_argument("--framework", action="append", help="limit to these frameworks")
    parser.add_argument("--scenario", action="append", help="limit to these scenarios")
    parser.add_argument(
        "--check", action="store_true", help="compare with goldens instead of writing"
    )
    args = parser.parse_args()

    failures = 0
    for scenario in load_scenarios():
        if args.scenario and scenario["name"] not in args.scenario:
            continue
        for framework in scenario["frameworks"]:
            if args.framework and framework not in args.framework:
                continue
            if framework not in BUILDERS:
                print(f"skip  {framework:12} {scenario['name']:10} (no builder yet)")
                continue
            path = GOLDEN / framework / f"{scenario['name']}.jsonl"
            try:
                events = await record_scenario(build(framework, scenario), scenario)
            except Exception as exc:  # noqa: BLE001
                failures += 1
                print(f"FAIL  {framework:12} {scenario['name']:10} {type(exc).__name__}: {exc}")
                continue
            if args.check:
                same = path.exists() and read_jsonl(path) == events
                failures += 0 if same else 1
                print(f"{'ok' if same else 'DRIFT':5} {framework:12} {scenario['name']:10}")
            else:
                write_jsonl(path, events)
                print(
                    f"wrote {framework:12} {scenario['name']:10} {len(events):4} events -> {path.relative_to(ROOT)}"
                )
    return 1 if failures else 0


if __name__ == "__main__":
    sys.exit(asyncio.run(main()))
