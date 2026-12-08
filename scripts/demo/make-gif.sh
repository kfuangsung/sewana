#!/usr/bin/env bash
# Rebuild docs/assets/demo.gif: record the Deep Agents example's run, replay it through the
# real workspace offscreen (no window opens), and encode the frames with ffmpeg.
#
#   scripts/demo/make-gif.sh            # needs uv, ffmpeg and a GPU or software Vulkan
set -euo pipefail
cd "$(dirname "$0")/../.."

export CREWAI_DISABLE_TELEMETRY=true
uv run -q --project examples/deep_agent_research python scripts/demo/record_stream.py \
  examples/deep_agent_research/agent.py:graph \
  "Research Bangkok's canals and write me a short report." target/demo/stream.jsonl

cargo test -q --release -p sewana-app demo_frames -- --ignored --exact app::tests::demo_frames

mkdir -p docs/assets
# One palette for the whole clip (UI colours are few); only changed rectangles are stored.
ffmpeg -loglevel error -y -f concat -safe 0 -i target/demo/frames/frames.txt -fps_mode vfr \
  -vf "scale=1280:-1:flags=lanczos,split[a][b];[a]palettegen=max_colors=192:stats_mode=diff[p];[b][p]paletteuse=dither=none:diff_mode=rectangle" \
  -loop 0 docs/assets/demo.gif
ls -lh docs/assets/demo.gif
