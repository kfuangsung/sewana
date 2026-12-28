# Deploy an agent

Everything needed to run an agent in a container and reach it from the Sewana app.

| File | What it is |
| --- | --- |
| `agent.py` | The agent. Replace it with your own. |
| `requirements.txt` | What it needs. Change `langgraph` to your framework, add your model's package. |
| `Dockerfile` | Works on any host that runs containers. |
| `compose.yaml`, `Caddyfile` | The agent on your own server, with automatic HTTPS. |
| `postgres_server.py` | For LangGraph: keep the agent's memory in Postgres. |

Try it here first:

```sh
docker build -t my-agent .
docker run --rm -p 8000:8000 -e SEWANA_TOKEN=change-me my-agent
```

Then add `http://127.0.0.1:8000/` with the token `change-me` in the app. The
[deployment guide](https://kfuangsung.github.io/sewana/deploy.html) covers your own server,
Google Cloud Run, Azure Container Apps and AWS.
