# LlamaIndex

Requires Python 3.11 to 3.13.

```python
from llama_index.protocols.ag_ui.agent import AGUIChatWorkflow
from sewana import serve

workflow = AGUIChatWorkflow(llm=my_function_calling_llm, backend_tools=[search_notes])
serve(workflow)
```

Any `Workflow` that takes `input_data` and writes the AG-UI workflow events works; a plain
`AgentWorkflow` does not emit them. Tool results arrive in the messages snapshot rather
than as separate result events, which the app handles the same way. Interrupts are not
supported by the LlamaIndex integration.

Example: [`examples/llamaindex_rag`](https://github.com/kfuangsung/sewana/tree/main/examples/llamaindex_rag).
