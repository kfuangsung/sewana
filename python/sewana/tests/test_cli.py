"""The two ``sewana`` commands (this package and the desktop app) hand each other's
subcommands over, whichever comes first on PATH."""

import os
import stat
import sys
from pathlib import Path

import pytest

from sewana.cli import FORWARDED_ENV, find_other, forward_to_app

posix_only = pytest.mark.skipif(os.name == "nt", reason="uses a shell script as the fake app")


def fake_app(directory: Path, record: Path) -> Path:
    directory.mkdir(parents=True, exist_ok=True)
    app = directory / "sewana"
    app.write_text(f'#!/bin/sh\necho "$@|${FORWARDED_ENV}" > {record}\nexit 7\n')
    app.chmod(app.stat().st_mode | stat.S_IXUSR | stat.S_IXGRP | stat.S_IXOTH)
    return app


@posix_only
def test_find_other_skips_itself(tmp_path: Path) -> None:
    me = fake_app(tmp_path / "me", tmp_path / "unused")
    other = fake_app(tmp_path / "other", tmp_path / "unused")
    path = os.pathsep.join([str(tmp_path / "empty"), str(me.parent), str(other.parent)])
    assert find_other(path, me) == other
    assert find_other(str(me.parent), me) is None


@posix_only
def test_app_commands_are_forwarded(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    record = tmp_path / "args"
    app = fake_app(tmp_path / "bin", record)
    monkeypatch.setenv("PATH", str(app.parent))
    monkeypatch.delenv(FORWARDED_ENV, raising=False)

    assert forward_to_app(["tail", "http://x/", "-m", "hi"], Path(sys.executable)) == 7
    assert record.read_text().strip() == "tail http://x/ -m hi|1"
    assert forward_to_app(["serve", "agent.py:graph"], Path(sys.executable)) is None


@posix_only
def test_forwarded_call_never_forwards_again(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    app = fake_app(tmp_path / "bin", tmp_path / "args")
    monkeypatch.setenv("PATH", str(app.parent))
    monkeypatch.setenv(FORWARDED_ENV, "1")

    assert forward_to_app(["open"], Path(sys.executable)) == 2
    assert "desktop app" in capsys.readouterr().err
    assert forward_to_app([], Path(sys.executable)) is None
    assert not (tmp_path / "args").exists()
