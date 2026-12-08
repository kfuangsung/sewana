# sewana-core

AG-UI 1.0 protocol types for Rust: every event, message and `RunAgentInput`, with JSON Patch
support for `STATE_DELTA`. Unknown event and outcome types parse instead of failing, so
clients keep working against newer agents. No async runtime, no GPUI. Part of
[Sewana](https://github.com/kfuangsung/sewana).
