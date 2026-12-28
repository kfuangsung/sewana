#!/usr/bin/env bash
# Build examples/deploy with this checkout's sewana and check that the container behaves:
# locked without a token, healthy, not root, resumable, quick to stop, reachable over HTTPS.
# With --postgres, also that LangGraph's memory survives a restart.
#
#   scripts/test-container.sh [--postgres]      needs docker (with compose) and uv
set -euo pipefail
cd "$(dirname "$0")/.."

work="$(mktemp -d)"
name="sewana-test-$$"
token=test-token
cleanup() {
  (cd "$work" && docker compose -p "$name" down -v --rmi local >/dev/null 2>&1) || true
  docker rm -fv "$name" "$name-db" >/dev/null 2>&1 || true
  docker network rm "$name" >/dev/null 2>&1 || true
  docker rmi "$name" "$name-pg" >/dev/null 2>&1 || true
  rm -rf "$work"
}
trap cleanup EXIT
ok() { echo "ok    $1"; }
fail() { echo "FAIL  $1"; docker logs "$name" 2>&1 | tail -20; exit 1; }

cp -r examples/deploy/. "$work"
uv build -q --wheel -o "$work" python/sewana
wheel="$(basename "$work"/sewana-*.whl)"
echo "./$wheel[langgraph]" > "$work/requirements.txt"
docker build -q -t "$name" "$work" >/dev/null
ok "builds"

if docker run --rm "$name" >"$work/out" 2>&1; then fail "started without a token"; fi
grep -q SEWANA_TOKEN "$work/out" || fail "does not say a token is missing"
ok "refuses to start without a token"

# PORT as a host would set it; docker picks the outside port.
start() { docker run -d --name "$name" -e SEWANA_TOKEN=$token "$@" >/dev/null; }
wait_healthy() {
  url="http://$(docker port "$name" "$1" | head -1)"
  for _ in $(seq 60); do curl -fs "$url/health" >/dev/null 2>&1 && return; sleep 0.5; done
  fail "never became healthy"
}
input() {
  printf '{"threadId":"%s","runId":"r","state":{},"messages":[{"id":"%s","role":"user","content":"hi"}],"tools":[],"context":[],"forwardedProps":{}}' "$1" "$2"
}
post() { curl -sS -m 30 -H 'content-type: application/json' -H "authorization: Bearer $token" "$@"; }

start -e PORT=8080 -p 127.0.0.1::8080 "$name"
wait_healthy 8080
ok "healthy on \$PORT"
[ "$(docker exec "$name" id -u)" != 0 ] || fail "runs as root"
ok "does not run as root"
[ "$(curl -s -o /dev/null -w '%{http_code}' "$url/info")" = 401 ] || fail "open without the token"
ok "locked without the token"

post -D "$work/head" -H 'sewana-resumable: 1' -d "$(input t u1)" "$url/" >"$work/run"
grep -q RUN_FINISHED "$work/run" || fail "the run did not finish"
run="$(tr -d '\r' <"$work/head" | sed -n 's/^sewana-run: //Ip')"
last="$(sed -n 's/^id: //p' "$work/run" | tail -1)"
post -H "last-event-id: $((last - 1))" "$url/runs/$run" | grep -q RUN_FINISHED || fail "could not resume"
ok "runs the agent, and resumes"

began=$SECONDS
docker stop -t 30 "$name" >/dev/null
[ $((SECONDS - began)) -lt 10 ] || fail "slow to stop"
ok "stops in time"
docker rm -v "$name" >/dev/null

if [ "${1:-}" = --postgres ]; then
  printf '%s\n' langgraph-checkpoint-postgres 'psycopg[binary,pool]' >>"$work/requirements.txt"
  docker build -q -t "$name-pg" "$work" >/dev/null
  docker network create "$name" >/dev/null
  docker run -d --name "$name-db" --network "$name" -e POSTGRES_PASSWORD=pw postgres:16-alpine >/dev/null
  for _ in $(seq 60); do docker exec "$name-db" pg_isready -h 127.0.0.1 -U postgres >/dev/null 2>&1 && break; sleep 0.5; done
  serve_pg() {
    start --network "$name" -p 127.0.0.1::8000 \
      -e DATABASE_URL="postgresql://postgres:pw@$name-db/postgres" \
      "$name-pg" uvicorn postgres_server:app --host 0.0.0.0
    wait_healthy 8000
  }
  saved() { docker exec "$name-db" psql -U postgres -Atc "select count(*) from checkpoints where thread_id = 't'"; }
  serve_pg
  post -d "$(input t u1)" "$url/" | grep -q RUN_FINISHED || fail "the run did not finish"
  before="$(saved)"
  [ "$before" -gt 0 ] || fail "nothing was saved"
  docker rm -fv "$name" >/dev/null
  serve_pg
  post -d "$(input t u2)" "$url/" >"$work/run"
  grep -q RUN_FINISHED "$work/run" || fail "the second run did not finish"
  [ "$(saved)" -gt "$before" ] || fail "the thread did not carry on"
  ok "memory in Postgres survives a restart"
  docker rm -fv "$name" >/dev/null
fi

cd "$work"
export DOMAIN=localhost SEWANA_TOKEN=$token HTTP_PORT=0 HTTPS_PORT=0
docker compose -p "$name" up -d --build --quiet-pull >/dev/null 2>&1 || fail "compose did not start"
port="$(docker compose -p "$name" port caddy 443 | sed 's/.*://')"
https() { curl -sk -m 30 --resolve "localhost:$port:127.0.0.1" "$@"; }
for _ in $(seq 60); do https -f "https://localhost:$port/health" >/dev/null 2>&1 && break; sleep 0.5; done
https -H 'content-type: application/json' -H "authorization: Bearer $token" -d "$(input t u1)" \
  "https://localhost:$port/" | grep -q RUN_FINISHED || fail "no run over HTTPS"
https -H "authorization: Bearer $token" -H 'accept: text/html' "https://localhost:$port/" |
  grep -q "https://localhost" || fail "the page shows the wrong address"
ok "runs over HTTPS behind Caddy"
