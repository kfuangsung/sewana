# Run your agent in the cloud

The agent runs on a server, and the desktop app connects to it with a URL and a token. Any host
that runs containers will do. You need Sewana 0.2 or later on both sides.

[`examples/deploy`](https://github.com/kfuangsung/sewana/tree/main/examples/deploy) has
everything used below: copy the folder, put your agent in `agent.py`, and list what it needs in
`requirements.txt`.

> **What has been tested.** The container, resuming after a dropped connection, Docker Compose
> with HTTPS, and the Postgres setup are tested automatically. The Cloud Run, Azure and AWS
> steps follow each provider's documentation but **have not been tried on a real account yet**.
> Hosting and model calls cost money: check your provider's prices.

## Before you start

- **Use a long random token**: `openssl rand -hex 32`. Anyone who has it can run your agent, use
  its tools and spend your model credits. The server refuses to start on an open address without one.
- **Always use HTTPS.** Over plain HTTP the token can be read on the way. All the setups below
  include it.
- **Run one instance.** A run that lost its connection can only be resumed on the instance that
  has it. Restarting the server ends the runs in progress.
- **Give the agent only the access it needs.** Its tools run with the server's permissions.

## Your own server

You need a domain name pointing at the server, ports 80 and 443 open, and Docker.

```sh
cp .env.example .env      # set DOMAIN and SEWANA_TOKEN
docker compose up -d
```

[Caddy](https://caddyserver.com) gets the certificate and renews it. In the app, add an agent with
`https://your-domain/` and the token.

## Google Cloud Run

```sh
openssl rand -hex 32 | tr -d '\n' | gcloud secrets create sewana-token --data-file=-

gcloud run deploy my-agent --source . --region us-central1 \
  --allow-unauthenticated \
  --update-secrets=SEWANA_TOKEN=sewana-token:1 \
  --max-instances=1 --no-cpu-throttling --memory=1Gi --timeout=3600
```

- The service's account needs the **Secret Manager Secret Accessor** role on the secret.
- `--allow-unauthenticated` turns off Google's own login, which the app cannot do. Sewana's token
  still protects the agent.
- `--no-cpu-throttling` matters: otherwise Cloud Run only gives the container CPU while a request
  is open, and a run that lost its connection would stall. It also changes how you are billed.
- A request lasts at most [`--timeout`](https://docs.cloud.google.com/run/docs/configuring/request-timeout):
  5 minutes by default, 60 at most. The app reconnects to longer runs.

Read the token back with `gcloud secrets versions access 1 --secret=sewana-token`.

## Azure Container Apps

```sh
TOKEN=$(openssl rand -hex 32)

az containerapp up --name my-agent --resource-group my-group --source . \
  --ingress external --target-port 8000 --env-vars SEWANA_TOKEN="$TOKEN"

# Then keep the token as a secret, and run exactly one instance.
az containerapp secret set --name my-agent --resource-group my-group \
  --secrets sewana-token="$TOKEN"
az containerapp update --name my-agent --resource-group my-group \
  --set-env-vars SEWANA_TOKEN=secretref:sewana-token --min-replicas 1 --max-replicas 1
```

Azure ends every request after
[240 seconds](https://learn.microsoft.com/azure/container-apps/ingress-overview). The app
reconnects to longer runs. Other AG-UI clients would lose them.

## AWS (ECS Express Mode)

App Runner is
[closed to new customers](https://docs.aws.amazon.com/apprunner/latest/dg/apprunner-availability-change.html);
AWS recommends ECS Express Mode instead. Push the image to ECR, store the token in Secrets Manager,
and create the
[two IAM roles](https://docs.aws.amazon.com/AmazonECS/latest/developerguide/express-service-overview.html)
it asks for. The execution role also needs to read the secret.

```sh
aws ecs create-express-gateway-service --service-name my-agent \
  --execution-role-arn "$EXECUTION_ROLE_ARN" \
  --infrastructure-role-arn "$INFRASTRUCTURE_ROLE_ARN" \
  --primary-container "image=$IMAGE,containerPort=8000,secrets=[{name=SEWANA_TOKEN,valueFrom=$SECRET_ARN}]" \
  --health-check-path /health \
  --scaling-target minTaskCount=1,maxTaskCount=1 \
  --memory 1024
```

- Set the port and the health check: the defaults (80 and `/ping`) do not match.
- An Application Load Balancer drops connections that are silent for
  [60 seconds](https://docs.aws.amazon.com/elasticloadbalancing/latest/application/edit-load-balancer-attributes.html)
  by default. Sewana sends something every 15, so quiet runs stay connected.

## Keep LangGraph's memory

The app sends the conversation with every message, so ordinary chats carry on after a restart.
What LangGraph keeps for itself does not, unless you give it a database: shared state, and
approvals still waiting for an answer. `postgres_server.py` in the example shows how:

1. Add `langgraph-checkpoint-postgres` and `psycopg[binary,pool]` to `requirements.txt`.
2. Set `DATABASE_URL`, as a secret.
3. Change the last line of the `Dockerfile` to
   `CMD ["sh", "-c", "exec uvicorn postgres_server:app --host 0.0.0.0 --port ${PORT:-8000}"]`.

## If something goes wrong

| What you see | Why |
| --- | --- |
| The container stops at once: "lets anyone who can reach this machine run the agent" | `SEWANA_TOKEN` is not set. |
| "the agent rejected the credentials" | The token in the app differs from the server's. |
| "the agent's server no longer has the run" | The server restarted, or there is more than one instance. |
| Health checks fail | Point them at `/health`, on the port the container listens on. |

`curl https://your-agent/health` should print `{"status":"ok"}`.
`sewana tail https://your-agent/ --token … -m "Hello"` shows a run's raw events.
