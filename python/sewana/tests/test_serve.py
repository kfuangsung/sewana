"""Where ``serve()`` listens, and when it insists on a token."""

import pytest

from sewana.cli import main
from sewana.serve import is_loopback, resolve_port, resolve_token


@pytest.fixture(autouse=True)
def clean_env(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.delenv("PORT", raising=False)
    monkeypatch.delenv("SEWANA_TOKEN", raising=False)


@pytest.mark.parametrize("host", ["127.0.0.1", "127.1.2.3", "localhost", "::1", "[::1]"])
def test_loopback_needs_no_token(host: str) -> None:
    assert is_loopback(host)
    assert resolve_token(None, host=host, allow_unauthenticated=False) is None


@pytest.mark.parametrize("host", ["0.0.0.0", "::", "", "192.168.1.5", "agents.example.com"])
def test_public_host_needs_a_token(host: str, monkeypatch: pytest.MonkeyPatch) -> None:
    with pytest.raises(ValueError, match="SEWANA_TOKEN"):
        resolve_token(None, host=host, allow_unauthenticated=False)
    monkeypatch.setenv("SEWANA_TOKEN", "")  # set but empty is not a token
    with pytest.raises(ValueError, match="SEWANA_TOKEN"):
        resolve_token("", host=host, allow_unauthenticated=False)
    assert resolve_token(None, host=host, allow_unauthenticated=True) is None
    assert resolve_token("s3cret", host=host, allow_unauthenticated=False) == "s3cret"
    monkeypatch.setenv("SEWANA_TOKEN", "from-env")
    assert resolve_token(None, host=host, allow_unauthenticated=False) == "from-env"


def test_port_comes_from_the_environment(monkeypatch: pytest.MonkeyPatch) -> None:
    assert resolve_port(None) == 8000
    monkeypatch.setenv("PORT", "8080")
    assert resolve_port(None) == 8080
    assert resolve_port(9000) == 9000
    monkeypatch.setenv("PORT", "http")
    with pytest.raises(ValueError, match="PORT"):
        resolve_port(None)


def test_cli_refuses_before_loading_the_agent() -> None:
    with pytest.raises(SystemExit, match="--allow-unauthenticated"):
        main(["serve", "no_such_module:agent", "--host", "0.0.0.0"])
