# CrewAI

Requires Python 3.11 to 3.13 (CrewAI does not support 3.14 yet).

The AG-UI-native shape is a `Flow` whose state extends `CopilotKitState` and whose model
calls go through `copilotkit_stream`, so text and tool calls stream:

```python
from ag_ui_crewai import CopilotKitState, copilotkit_stream
from crewai.flow.flow import Flow, start
from litellm import acompletion

class Chat(Flow[CopilotKitState]):
    @start()
    async def chat(self):
        response = await copilotkit_stream(
            await acompletion(model="anthropic/claude-sonnet-5-5", messages=self.state.messages, stream=True)
        )
        self.state.messages.append(response.choices[0].message)

serve(Chat())
```

`ag-ui-crewai` ships FastAPI routes only; Sewana runs them in-process, so stdio launch works
too. Not wired yet: CrewAI's `@human_feedback` pause (it needs flow persistence).
CrewAI sends telemetry by default; set `CREWAI_DISABLE_TELEMETRY=true` to stop it.

Example: [`examples/crewai_flow`](https://github.com/kfuangsung/sewana/tree/main/examples/crewai_flow).
