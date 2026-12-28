# Any agent Sewana supports, as a container that runs on any host.
#
#   docker build -t my-agent .
#   docker run -p 8000:8000 -e SEWANA_TOKEN=change-me my-agent
FROM python:3.13-slim

WORKDIR /app
ENV PYTHONUNBUFFERED=1 \
    # The host's proxy terminates HTTPS and is all that can reach this container.
    FORWARDED_ALLOW_IPS=*

COPY . .
RUN pip install --no-cache-dir -r requirements.txt \
    && useradd --create-home agent
USER agent

EXPOSE 8000
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s CMD ["python", "-c", \
    "import os, urllib.request as r; r.urlopen('http://127.0.0.1:%s/health' % os.environ.get('PORT', 8000))"]

# Listens on $PORT when the host sets it, else 8000. Refuses to start without SEWANA_TOKEN.
CMD ["sewana", "serve", "agent.py:graph", "--host", "0.0.0.0"]
