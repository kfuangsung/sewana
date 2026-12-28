"""Pick the right framework adapter for an agent object.

Detection looks at the object's class hierarchy by module name first, so no
framework is imported just to ask "is this yours?". The matching adapter module
is imported only once a match is found.
"""

from __future__ import annotations

import importlib
from collections.abc import Callable
from typing import Any

from sewana.adapters import AgentAdapter, MissingExtraError
from sewana.branding import Logo, brand

# (framework id, extra, module prefixes of the agent's classes, adapter module)
_FRAMEWORKS: list[tuple[str, str, tuple[str, ...], str]] = [
    ("langgraph", "langgraph", ("langgraph.",), "sewana.adapters.langgraph"),
    ("pydantic_ai", "pydantic-ai", ("pydantic_ai.",), "sewana.adapters.pydantic_ai"),
    ("crewai", "crewai", ("crewai.",), "sewana.adapters.crewai"),
    ("llamaindex", "llamaindex", ("llama_index.",), "sewana.adapters.llamaindex"),
]


def _class_modules(obj: Any) -> list[str]:
    return [f"{cls.__module__}." for cls in type(obj).__mro__]


def detect_framework(agent: Any) -> str | None:
    """Return the framework id for ``agent``, or ``None`` if it is not recognised."""
    if isinstance(agent, AgentAdapter):
        return getattr(agent, "framework", "custom")
    modules = _class_modules(agent)
    for framework, _extra, prefixes, _module in _FRAMEWORKS:
        if any(m.startswith(p) for m in modules for p in prefixes):
            return framework
    return None


def adapt(
    agent: Any,
    *,
    name: str | None = None,
    logo: Logo | None = None,
    accent: str | None = None,
    welcome: str | None = None,
    **options: Any,
) -> AgentAdapter:
    """Wrap ``agent`` in the AG-UI adapter for its framework.

    ``agent`` may already be an :class:`AgentAdapter`, which is then returned itself.
    ``logo``, ``accent`` and ``welcome`` are how the agent looks in the app; see
    :func:`sewana.serve`. Extra keyword ``options`` are passed to the framework adapter.
    """
    adapter = _adapt(agent, name=name, **options)
    return brand(adapter, logo=logo, accent=accent, welcome=welcome)


def _adapt(agent: Any, *, name: str | None, **options: Any) -> AgentAdapter:
    if isinstance(agent, AgentAdapter):
        return agent
    modules = _class_modules(agent)
    for framework, extra, prefixes, module_name in _FRAMEWORKS:
        if not any(m.startswith(p) for m in modules for p in prefixes):
            continue
        try:
            module = importlib.import_module(module_name)
        except ImportError as exc:  # the framework is present but its adapter package is not
            raise MissingExtraError(framework, extra, exc) from exc
        factory: Callable[..., AgentAdapter] = module.create_adapter
        return factory(agent, name=name, **options)
    supported = ", ".join(f for f, *_ in _FRAMEWORKS)
    raise TypeError(
        f"sewana cannot serve {type(agent).__module__}.{type(agent).__qualname__}: "
        f"expected an agent from one of: {supported}, or an object implementing "
        "sewana.AgentAdapter"
    )
