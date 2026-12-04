# sewana-transport

AG-UI transports for Rust clients: HTTP + Server-Sent Events (retries, idle timeout, cancel,
bearer auth) and stdio for locally launched agents (`sewana serve ... -t stdio`). I/O runs on a
private Tokio runtime and events arrive on an `async_channel`, so GPUI or any other executor can
consume them. Part of [Sewana](https://github.com/kfuangsung/sewana).
