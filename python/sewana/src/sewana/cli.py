"""``sewana`` command line.

sewana serve module:agent            # import ``agent`` from an importable module
sewana serve path/to/file.py:agent   # or from a file
sewana serve app.py:agent -t stdio
sewana info module:agent             # print the detected framework and exit

The desktop app installs a ``sewana`` command too (``open``, ``tail``). Whichever comes first
on PATH hands the other's subcommands to the other one.
"""

from __future__ import annotations

import argparse
import base64
import importlib
import importlib.util
import json
import os
import subprocess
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


#: Subcommands that belong to the desktop app.
APP_COMMANDS = ("open", "tail")
#: Set on a forwarded call; a forwarded call never forwards again.
FORWARDED_ENV = "SEWANA_FORWARDED"
RELEASES_URL = "https://github.com/kfuangsung/sewana/releases"


def find_other(path: str, me: Path | None) -> Path | None:
    """The first ``sewana`` executable on ``path`` (a PATH string) that is not ``me``."""
    names = ("sewana.exe", "sewana") if os.name == "nt" else ("sewana",)
    mine: set[Path] = set()
    if me is not None:
        mine = {me.resolve(), me.with_name(me.name + ".exe").resolve()}
    for directory in path.split(os.pathsep):
        if not directory:
            continue
        for name in names:
            candidate = Path(directory) / name
            if (
                candidate.is_file()
                and os.access(candidate, os.X_OK)
                and candidate.resolve() not in mine
            ):
                return candidate
    return None


def forward_to_app(argv: list[str], me: Path | None) -> int | None:
    """Run the desktop app for its subcommands (and for a bare ``sewana``).

    Returns its exit code, or ``None`` when the command is ours.
    """
    if argv and argv[0] not in APP_COMMANDS:
        return None
    app = None
    if not os.environ.get(FORWARDED_ENV):
        app = find_other(os.environ.get("PATH", ""), me)
    if app is None:
        if not argv:
            return None  # let argparse print the usage
        print(
            f"`sewana {argv[0]}` is the Sewana desktop app, which is not on PATH.\n"
            f"Download it from {RELEASES_URL} or run: cargo install sewana-app",
            file=sys.stderr,
        )
        return 2
    return subprocess.run(
        [str(app), *argv], check=False, env={**os.environ, FORWARDED_ENV: "1"}
    ).returncode


def main(argv: list[str] | None = None) -> int:
    from sewana import __version__

    if argv is None:
        argv = sys.argv[1:]
        code = forward_to_app(argv, Path(sys.argv[0]))
        if code is not None:
            return code

    parser = argparse.ArgumentParser(
        prog="sewana",
        description="Serve AG-UI agents to Sewana.",
        epilog="`sewana open` and `sewana tail` run the Sewana desktop app.",
    )
    parser.add_argument("--version", action="version", version=f"sewana {__version__}")
    sub = parser.add_subparsers(dest="command", required=True)

    serve_p = sub.add_parser("serve", help="serve an agent over AG-UI")
    serve_p.add_argument("agent", help="MODULE:NAME or FILE.py:NAME")
    serve_p.add_argument("-t", "--transport", choices=["http", "stdio"], default="http")
    serve_p.add_argument("--host", default="127.0.0.1")
    serve_p.add_argument("--port", type=int, help="default: $PORT, else 8000")
    serve_p.add_argument("--path", default="/")
    serve_p.add_argument("--name", help="display name (defaults to the agent's own)")
    serve_p.add_argument("--token", help="require this bearer token (default: $SEWANA_TOKEN)")
    serve_p.add_argument(
        "--allow-unauthenticated",
        action="store_true",
        help="allow a --host other machines can reach without a token",
    )

    serve_p.add_argument("--logo", help="picture shown in the app (PNG, JPEG, WebP or GIF)")
    serve_p.add_argument("--accent", help="colour of the app's buttons, e.g. '#0F766E'")
    serve_p.add_argument("--welcome", help="what an empty chat says")

    info_p = sub.add_parser("info", help="print what sewana detects for an agent")
    info_p.add_argument("agent")

    args = parser.parse_args(argv)
    if args.command == "serve" and args.transport == "stdio":
        # stdout is the protocol channel: claim it before the agent module prints anything.
        from sewana.transports.stdio import claim_stdout

        claim_stdout()
    if args.command == "serve" and args.transport == "http":
        # Check before importing the agent, which can take a while.
        from sewana.serve import resolve_port, resolve_token

        try:
            args.port = resolve_port(args.port)
            args.token = resolve_token(
                args.token, host=args.host, allow_unauthenticated=args.allow_unauthenticated
            )
        except ValueError as exc:
            raise SystemExit(f"sewana: {exc}") from None
    if args.command == "serve":
        from sewana.branding import load_branding

        try:
            load_branding(args.logo, args.accent, args.welcome)
        except ValueError as exc:
            raise SystemExit(f"sewana: {exc}") from None
    agent = load_object(args.agent)

    if args.command == "info":
        from sewana.detect import adapt
        from sewana.transports import agent_info

        info = agent_info(adapt(agent))
        logo = info.get("branding", {}).get("logo")
        if logo:
            kind, _, data = logo.removeprefix("data:").partition(";base64,")
            info["branding"]["logo"] = f"{kind}, {len(base64.b64decode(data))} bytes"
        print(json.dumps(info, indent=2))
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
        allow_unauthenticated=args.allow_unauthenticated,
        logo=args.logo,
        accent=args.accent,
        welcome=args.welcome,
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
