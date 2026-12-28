"""How an agent looks in the app: a logo, an accent colour and a welcome text."""

from __future__ import annotations

import base64
import os
import re
from dataclasses import dataclass, replace
from pathlib import Path

from sewana.adapters import AgentAdapter

#: A path to a PNG, JPEG, WebP or GIF file, or its bytes.
Logo = str | os.PathLike[str] | bytes

MAX_LOGO_BYTES = 256 * 1024
MAX_WELCOME_CHARS = 500
_ACCENT = re.compile(r"#(?:[0-9a-fA-F]{3}|[0-9a-fA-F]{6})")


@dataclass(frozen=True)
class Branding:
    #: A ``data:`` URL.
    logo: str | None = None
    #: ``#rrggbb``
    accent: str | None = None
    welcome: str | None = None

    def to_dict(self) -> dict[str, str]:
        parts = {"logo": self.logo, "accent": self.accent, "welcome": self.welcome}
        return {key: value for key, value in parts.items() if value is not None}


def load_branding(
    logo: Logo | None = None, accent: str | None = None, welcome: str | None = None
) -> Branding:
    """Read and check what ``serve()`` was given. Raises ``ValueError`` with what to change."""
    if accent is not None:
        if not _ACCENT.fullmatch(accent):
            raise ValueError(f"accent must be a colour such as '#0F766E', got {accent!r}")
        if len(accent) == 4:
            accent = "#" + "".join(digit * 2 for digit in accent[1:])
    if welcome is not None:
        welcome = welcome.strip()
        if len(welcome) > MAX_WELCOME_CHARS:
            raise ValueError(
                f"welcome is {len(welcome)} characters long; the most is {MAX_WELCOME_CHARS}"
            )
    return Branding(None if logo is None else _data_url(logo), accent, welcome or None)


def _data_url(logo: Logo) -> str:
    if isinstance(logo, bytes):
        data, what = logo, "logo"
    else:
        path = Path(logo).expanduser().resolve()
        what = f"logo {path}"
        try:
            with path.open("rb") as file:
                data = file.read(MAX_LOGO_BYTES + 1)
        except OSError as exc:
            raise ValueError(f"cannot read {what}: {exc.strerror or exc}") from None
    if len(data) > MAX_LOGO_BYTES:
        raise ValueError(f"{what} is larger than {MAX_LOGO_BYTES // 1024} KB")
    if data.startswith(b"\x89PNG\r\n\x1a\n"):
        kind = "png"
    elif data.startswith(b"\xff\xd8\xff"):
        kind = "jpeg"
    elif data.startswith((b"GIF87a", b"GIF89a")):
        kind = "gif"
    elif data[:4] == b"RIFF" and data[8:12] == b"WEBP":
        kind = "webp"
    else:
        raise ValueError(f"{what} is not a PNG, JPEG, WebP or GIF picture")
    return f"data:image/{kind};base64,{base64.b64encode(data).decode()}"


def brand(
    adapter: AgentAdapter,
    *,
    logo: Logo | None = None,
    accent: str | None = None,
    welcome: str | None = None,
) -> AgentAdapter:
    """Give ``adapter`` a look. What is ``None`` stays as it was."""
    given = load_branding(logo, accent, welcome).to_dict()
    if given:
        adapter.branding = replace(branding_of(adapter), **given)  # type: ignore[attr-defined]
    return adapter


def branding_of(adapter: AgentAdapter) -> Branding:
    branding = getattr(adapter, "branding", None)
    return branding if isinstance(branding, Branding) else Branding()
