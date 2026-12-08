"""A Deep Agents researcher: plans, delegates to subagents, writes a report file.

    uv run sewana serve agent.py:graph            # HTTP on 127.0.0.1:8000

Sewana shows the plan (write_todos) in the Plan panel, each subagent as a nested block
and in the Agents panel, and the files the agent writes in the Files panel.

Set SEWANA_MODEL to a LangChain model string (e.g. "anthropic:claude-sonnet-5-5") for
real research; without it a scripted model plays one research session, offline and free.
"""

import os

from deepagents import create_deep_agent
from langchain.agents.middleware import TodoListMiddleware

INSTRUCTIONS = """You are a careful researcher. For every request:
1. Write a short plan with write_todos and keep it updated.
2. Delegate focused questions to subagents with the task tool.
3. Save the findings as a markdown report with write_file at /report.md.
4. Answer with a short summary that points to the report."""

REPORT = """# Bangkok's canals (khlong)

## Why they matter
- Bangkok was once called the "Venice of the East": canals were its streets.
- Most were filled in for roads during the 20th century.

## Today
- Khlong Saen Saep still runs a commuter boat service.
- Thonburi's canals keep floating markets and stilt houses.

## Sources
Scripted demo content; set SEWANA_MODEL for real research.
"""

SCRIPT = [
    {
        "tool_calls": [
            {
                "name": "write_todos",
                "args": {
                    "todos": [
                        {
                            "content": "Look into the history of Bangkok's canals",
                            "status": "in_progress",
                        },
                        {
                            "content": "Find out how the canals are used today",
                            "status": "pending",
                        },
                        {
                            "content": "Write the report to /report.md",
                            "status": "pending",
                        },
                    ]
                },
            }
        ]
    },
    {
        "tool_calls": [
            {
                "name": "task",
                "args": {
                    "description": "Summarise the history of Bangkok's canals in three bullet points.",
                    "subagent_type": "general-purpose",
                },
            }
        ]
    },
    {
        "text": "Canals were Bangkok's main transport in the 19th century, which earned it the name "
        "'Venice of the East'. Most were filled in for roads during the 20th century."
    },
    {
        "tool_calls": [
            {
                "name": "write_todos",
                "args": {
                    "todos": [
                        {
                            "content": "Look into the history of Bangkok's canals",
                            "status": "completed",
                        },
                        {
                            "content": "Find out how the canals are used today",
                            "status": "in_progress",
                        },
                        {
                            "content": "Write the report to /report.md",
                            "status": "pending",
                        },
                    ]
                },
            }
        ]
    },
    {
        "tool_calls": [
            {
                "name": "task",
                "args": {
                    "description": "How are Bangkok's remaining canals used today?",
                    "subagent_type": "general-purpose",
                },
            }
        ]
    },
    {
        "text": "Khlong Saen Saep runs a commuter boat service; Thonburi's canals keep floating "
        "markets and stilt-house neighbourhoods alive."
    },
    {
        "tool_calls": [
            {
                "name": "write_file",
                "args": {"file_path": "/report.md", "content": REPORT},
            }
        ]
    },
    {
        "tool_calls": [
            {
                "name": "write_todos",
                "args": {
                    "todos": [
                        {
                            "content": "Look into the history of Bangkok's canals",
                            "status": "completed",
                        },
                        {
                            "content": "Find out how the canals are used today",
                            "status": "completed",
                        },
                        {
                            "content": "Write the report to /report.md",
                            "status": "completed",
                        },
                    ]
                },
            }
        ]
    },
    {
        "text": "Two subagents covered the **history** and the **present-day use** of "
        "Bangkok's canals (*khlong*).\n\n"
        "| Then | Now |\n"
        "| --- | --- |\n"
        '| The city\'s main streets: the "Venice of the East" | Commuter boats on Khlong Saen Saep |\n'
        "| Most filled in for roads in the 20th century | Floating markets and stilt houses in Thonburi |\n\n"
        "The full report is in `/report.md` (see the **Files** panel)."
    },
]


def make_model():
    name = os.environ.get("SEWANA_MODEL")
    if name:
        from langchain.chat_models import init_chat_model

        return init_chat_model(name)
    from sewana.testing.fake_models import fake_chat_model

    return fake_chat_model(SCRIPT)


graph = create_deep_agent(
    model=make_model(),
    system_prompt=INSTRUCTIONS,
    # Deep Agents 0.7 no longer adds write_todos by default; the Plan panel uses it.
    middleware=[TodoListMiddleware()],
    name="deep-researcher",
)

if __name__ == "__main__":
    import sewana

    sewana.serve(graph)
