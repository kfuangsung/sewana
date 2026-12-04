"""``sewana`` command line.

sewana serve module:agent            # import ``agent`` from an importable module
sewana serve path/to/file.py:agent   # or from a file
sewana serve app.py:agent -t stdio
sewana info module:agent             # print the detected framework and exit
"""

from __future__ import annotations

import argparse
import importlib
import importlib.util
import json
import os
import sys
from pathlib import Path
from typing import Any


def load_object(spec: str) -> Any:
    """Load ``module:attr`` or ``file.py:attr`` (``attr`` may be dotted).

    To pass adapter options from the CLI, export an adapter instead of the bare agent:
    ``agent = sewana.adapt(my_agent, deps_factory=...)``.
    """
    target, sep, attr = spec.rpartition(":")
    if not sep or not target or not attr:
        raise SystemExit(f"expected MODULE:NAME or FILE.py:NAME, got {spec!r}")
    if target.endswith(".py") or os.sep in target or "/" in target:
        path = Path(target).resolve()
        if not path.exists():
            raise SystemExit(f"no such file: {path}")
        sys.path.insert(0, str(path.parent))
        module_spec = importlib.util.spec_from_file_location(path.stem, path)
        assert module_spec and module_spec.loader
        module = importlib.util.module_from_spec(module_spec)
        sys.modules[path.stem] = module
        module_spec.loader.exec_module(module)
    else:
        sys.path.insert(0, os.getcwd())
        module = importlib.import_module(target)
    obj: Any = module
    for part in attr.split("."):
        obj = getattr(obj, part)
    return obj


def main(argv: list[str] | None = None) -> int:
    from sewana import __version__

    parser = argparse.ArgumentParser(prog="sewana", description="Serve AG-UI agents to Sewana.")
    parser.add_argument("--version", action="version", version=f"sewana {__version__}")
    sub = parser.add_subparsers(dest="command", required=True)

    serve_p = sub.add_parser("serve", help="serve an agent over AG-UI")
    serve_p.add_argument("agent", help="MODULE:NAME or FILE.py:NAME")
    serve_p.add_argument("-t", "--transport", choices=["http", "stdio"], default="http")
    serve_p.add_argument("--host", default="127.0.0.1")
    serve_p.add_argument("--port", type=int, default=8000)
    serve_p.add_argument("--path", default="/")
    serve_p.add_argument("--name", help="display name (defaults to the agent's own)")
    serve_p.add_argument("--token", help="require this bearer token (default: $SEWANA_TOKEN)")

    info_p = sub.add_parser("info", help="print what sewana detects for an agent")
    info_p.add_argument("agent")

    args = parser.parse_args(argv)
    if args.command == "serve" and args.transport == "stdio":
        # stdout is the protocol channel: keep import-time prints off it.
        real_stdout, sys.stdout = sys.stdout, sys.stderr
        try:
            agent = load_object(args.agent)
        finally:
            sys.stdout = real_stdout
    else:
        agent = load_object(args.agent)

    if args.command == "info":
        from sewana.detect import adapt
        from sewana.transports import agent_info

        print(json.dumps(agent_info(adapt(agent)), indent=2))
        return 0

    from sewana.serve import serve

    serve(
        agent,
        transport=args.transport,
        name=args.name,
        host=args.host,
        port=args.port,
        path=args.path,
        token=args.token,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
