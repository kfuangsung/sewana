"""Serve the LangGraph agent with its memory in Postgres, so it survives a restart.

    DATABASE_URL=postgresql://... SEWANA_TOKEN=... uvicorn postgres_server:app --host 0.0.0.0

`sewana serve` cannot do this for you: the Postgres checkpointer has to be opened inside the
running server. Needs `langgraph-checkpoint-postgres` and `psycopg[binary,pool]`.
"""

import os
from contextlib import asynccontextmanager

from fastapi import FastAPI
from langgraph.checkpoint.postgres.aio import AsyncPostgresSaver
from psycopg.rows import dict_row
from psycopg_pool import AsyncConnectionPool

from agent import build
from sewana import adapt
from sewana.transports.http import create_router


@asynccontextmanager
async def lifespan(app: FastAPI):
    options = {"autocommit": True, "prepare_threshold": 0, "row_factory": dict_row}
    async with AsyncConnectionPool(os.environ["DATABASE_URL"], kwargs=options, open=False) as pool:
        checkpointer = AsyncPostgresSaver(pool)
        await checkpointer.setup()
        agent = adapt(build(checkpointer))
        app.include_router(create_router(agent, token=os.environ["SEWANA_TOKEN"]))
        yield


app = FastAPI(lifespan=lifespan)
