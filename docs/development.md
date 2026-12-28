# Development

## Layout

See the repo tree in the design doc. In short: `crates/` is the Rust workspace, `python/sewana`
the Python package, `conformance/` the scenarios and golden streams both sides test against,
and `examples/` contains runnable agents.

## Prerequisites

- Rust: `rust-toolchain.toml` pins 1.100.1; rustup installs it on first build.
- Python: [uv](https://docs.astral.sh/uv/) 0.9+, Python 3.11 to 3.13.
- Linux system packages for GPUI (Debian/Ubuntu):

  ```sh
  sudo apt install libfontconfig-dev libfreetype-dev libxkbcommon-dev libxkbcommon-x11-dev \
      libwayland-dev libx11-xcb-dev libvulkan-dev libzstd-dev
  ```

  The headless crates (`sewana-core`, `sewana-transport`, `sewana-store`) and the headless
  binary (`cargo build -p sewana-app --no-default-features`) do not need them. Without
  sudo, run `scripts/linux-gpui-sysroot.sh` once: it unpacks the headers into
  `target/sysroot`, and `.cargo/config.toml` points pkg-config there, so plain `cargo`
  commands then work. (Seeing "The system library `fontconfig` ... was not found"? One of
  these two steps is missing.)

## Everyday commands

```sh
cargo test                                   # headless crates (the default members)
cargo test --workspace                       # everything, GPUI included
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --check

cd python/sewana
uv sync --extra langgraph --extra deepagents --extra pydantic-ai
uv run pytest
uv run ruff check src tests
```

## Testing the UI without a screen

GUI tests run in invisible windows (GPUI Kit's test platform): they click buttons, type
into the composer and check what the views emit. They need no display and run in CI.

```sh
cargo test -p sewana-ui -p sewana-app                                      # UI tests
cargo test -p sewana-app screenshots -- --ignored                           # PNGs in target/screenshots/
cargo test --release -p sewana-app perf -- --ignored --nocapture            # frame-time gates
```

Screenshots render offscreen with the GPU (Vulkan, or a software driver such as lavapipe).
The perf gates stream ~10,000 tokens of markdown and a 60-tool-call Deep Agents session
through the real workspace and fail if the 95th-percentile frame (layout + paint) exceeds
16.7 ms. They measure the UI thread, not presentation on a real display; see
`docs/testing/manual-checklist.md` for the on-screen check.

Bearer tokens go to the system keychain, which the normal tests replace with a fake.
`scripts/test-linux-keychain.sh` tests the real thing against a throwaway GNOME keyring.

The README's demo GIF is made the same way: `scripts/demo/make-gif.sh` records a run of
`examples/deep_agent_research`, replays it through the workspace offscreen and encodes
`docs/assets/demo.gif` with ffmpeg. Rerun it after visible UI changes.

## Golden streams

Golden streams are the contract between the two halves:
- `python/sewana/tests/test_conformance.py` proves each adapter still produces them.
- `crates/sewana-core/tests/golden_roundtrip.rs` and `crates/sewana-store/tests/golden_replay.rs`
  prove the client consumes them.

```sh
uv run --project python/sewana python scripts/record_golden.py           # re-record all
uv run --project python/sewana python scripts/record_golden.py --check   # CI: fail on drift
cargo run -p sewana-store --example capability_matrix > docs/capabilities.md
INSTA_UPDATE=always cargo test -p sewana-store                           # refresh transcripts
```

Review a golden diff like a code diff: it is a behaviour change in a framework or adapter.

## Debugging an agent

```sh
cargo run -p sewana-app --no-default-features -- tail http://127.0.0.1:8000/ -m "hi" --transcript
cargo run -p sewana-app --no-default-features -- tail --stdio "uv run sewana serve agent.py:graph -t stdio"
```

## Docs site

The guide in `docs/guide` is an [mdBook](https://rust-lang.github.io/mdBook/); it includes
`docs/capabilities.md`, this file, the manual checklist, the decisions and
`crates/sewana-ui/examples/embed.rs` directly, so those stay the single source.

```sh
cargo install mdbook --locked
mdbook serve docs          # http://localhost:3000, rebuilt on save
```

## Benchmarks

The README's numbers come from these two commands. Run them on an idle computer with a release
build, or with the app from the Releases page:

```sh
cargo test --release -p sewana-app perf -- --ignored --nocapture   # frame times (headless)
scripts/bench-app.py target/release/sewana                         # start and memory
```

`bench-app.py` needs Linux with Wayland. It opens the app about a dozen times with temporary
profiles, so your own settings and chats are not touched. The first launch after a while is slower
than the ones after it, because the graphics driver and the disk cache have to warm up.

CI fails when the 95th-percentile frame takes longer than 16.7 ms. Start and memory are not checked
automatically.

## Releasing

1. Bump the version in `Cargo.toml` (workspace and the `sewana-*` dependency entries),
   `python/sewana/pyproject.toml` and `python/sewana/src/sewana/__init__.py`, and move the
   `CHANGELOG.md` notes under the new version heading.
2. `cargo package --workspace` and `uv build` (in `python/sewana`) must pass locally.
3. Run the manual checklist (`docs/testing/manual-checklist.md`) on each OS.
4. Tag `vX.Y.Z` and push the tag. `release.yml` checks the versions, builds the Python
   dist and the desktop builds (Linux tarball + AppImage, Windows zip), then
   waits for approval on the `release` environment before publishing crates and PyPI and
   creating a **draft** GitHub release.

Running `release.yml` by hand (workflow dispatch) builds everything and publishes nothing.
