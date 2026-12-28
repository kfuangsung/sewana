"""Logo, accent colour and welcome text."""

import base64
import json
from pathlib import Path

import httpx
import pytest

from sewana import adapt
from sewana.branding import MAX_LOGO_BYTES, branding_of
from sewana.cli import main
from sewana.transports import agent_info
from sewana.transports.http import create_app

PNG = b"\x89PNG\r\n\x1a\n" + b"pixels"


class Agent:
    framework = "custom"
    name = "orders"

    async def run(self, run_input):
        yield


def test_nothing_is_added_without_branding() -> None:
    assert "branding" not in agent_info(adapt(Agent()))


def test_logo_comes_from_a_file_or_bytes(tmp_path: Path) -> None:
    path = tmp_path / "logo.png"
    path.write_bytes(PNG)
    wanted = "data:image/png;base64," + base64.b64encode(PNG).decode()
    for logo in (path, str(path), PNG):
        assert agent_info(adapt(Agent(), logo=logo))["branding"] == {"logo": wanted}


def test_later_values_win_and_the_rest_stays() -> None:
    agent = adapt(Agent(), accent="#0F766E", welcome=" Ask me about orders ")
    adapt(agent, accent="#abc")
    assert branding_of(agent).to_dict() == {"accent": "#aabbcc", "welcome": "Ask me about orders"}


@pytest.mark.parametrize(
    ("options", "message"),
    [
        ({"accent": "teal"}, "such as '#0F766E'"),
        ({"accent": "#0F766E\n"}, "such as '#0F766E'"),
        ({"welcome": "x" * 501}, "501 characters"),
        ({"logo": "no/such/logo.png"}, "cannot read logo .*logo.png"),
        ({"logo": b"<svg/>"}, "not a PNG, JPEG, WebP or GIF"),
        ({"logo": PNG + b"x" * MAX_LOGO_BYTES}, "larger than 256 KB"),
    ],
)
def test_mistakes_are_explained(options: dict, message: str) -> None:
    with pytest.raises(ValueError, match=message):
        adapt(Agent(), **options)


async def test_info_has_it_and_the_start_page_does_not() -> None:
    app = create_app(adapt(Agent(), logo=PNG, accent="#0F766E"), token="s3cret")
    async with httpx.AsyncClient(transport=httpx.ASGITransport(app=app), base_url="http://t") as c:
        assert (await c.get("/info")).status_code == 401
        c.headers["Authorization"] = "Bearer s3cret"
        assert (await c.get("/info")).json()["branding"]["accent"] == "#0F766E"
        assert "branding" not in (await c.get("/")).json()["agent"]


def test_cli_checks_before_loading_the_agent() -> None:
    with pytest.raises(SystemExit, match="accent must be a colour"):
        main(["serve", "no_such_module:agent", "--accent", "teal"])


def test_cli_info_does_not_print_the_picture(tmp_path: Path, capsys) -> None:
    source = Path(__file__).read_text(encoding="utf-8").split("def test_nothing")[0]
    file = tmp_path / "branded_agent.py"
    file.write_text(source + "\nagent = adapt(Agent(), logo=PNG)\n", encoding="utf-8")
    assert main(["info", f"{file}:agent"]) == 0
    assert json.loads(capsys.readouterr().out)["branding"]["logo"] == "image/png, 14 bytes"
