#!/usr/bin/env python3
"""Measure how fast the Sewana app starts and how much memory it uses (Linux with Wayland).

    scripts/bench-app.py path/to/sewana

Opens the app about a dozen times, each with a fresh temporary profile and the built-in demo
agent, so your own settings, chats and API keys are never touched. Leave the computer alone
while it runs (about a minute and a half).

* Start: from launching the program to handing its first picture to the desktop, read from the
  Wayland protocol log.
* Memory: proportional set size (PSS), which counts shared libraries by the share each program
  uses. Memory on the graphics card is not included.
"""

import os
import re
import signal
import statistics
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

STARTS = 10
QUESTION = "Research Bangkok's canals and write a report"
FIRST_PICTURE = re.compile(r"wl_surface#\d+\.attach\((?!nil)")


class App:
    def __init__(self, exe: str, *args: str, log: bool = False) -> None:
        self.home = tempfile.TemporaryDirectory(prefix="sewana-bench-")
        env = {**os.environ, "SEWANA_HOME": self.home.name}
        if log:
            env["WAYLAND_DEBUG"] = "1"
        self.picture = threading.Event()
        self.started = time.monotonic()
        self.process = subprocess.Popen(
            [exe, "open", "--demo", *args],
            env=env,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.PIPE,
            text=True,
            errors="replace",
        )
        threading.Thread(target=self._read, daemon=True).start()

    def _read(self) -> None:
        assert self.process.stderr
        for line in self.process.stderr:
            if not self.picture.is_set() and FIRST_PICTURE.search(line):
                self.took = time.monotonic() - self.started
                self.picture.set()

    def memory(self) -> float:
        """PSS in MB."""
        rollup = Path(f"/proc/{self.process.pid}/smaps_rollup").read_text()
        return int(re.search(r"^Pss:\s+(\d+)", rollup, re.M).group(1)) / 1024

    def cpu(self) -> float:
        """Processor time used so far, in seconds."""
        fields = Path(f"/proc/{self.process.pid}/stat").read_text().rsplit(")", 1)[1].split()
        return (int(fields[11]) + int(fields[12])) / os.sysconf("SC_CLK_TCK")

    def __enter__(self) -> "App":
        return self

    def __exit__(self, *_: object) -> None:
        self.process.send_signal(signal.SIGTERM)
        try:
            self.process.wait(5)
        except subprocess.TimeoutExpired:
            self.process.kill()
            self.process.wait()
        self.home.cleanup()


def main() -> None:
    if len(sys.argv) != 2 or not os.environ.get("WAYLAND_DISPLAY"):
        raise SystemExit("usage: bench-app.py path/to/sewana   (in a Wayland session)")
    exe = sys.argv[1]

    times = []
    for _ in range(STARTS):
        with App(exe, log=True) as app:
            if not app.picture.wait(20):
                raise SystemExit("no picture after 20 seconds")
            times.append(app.took * 1000)
            time.sleep(0.5)
    print(f"start: median {statistics.median(times):.0f} ms, {min(times):.0f} to {max(times):.0f} ms")

    idle = []
    for _ in range(3):
        with App(exe) as app:
            time.sleep(6)
            before = app.cpu()
            time.sleep(4)
            idle.append(app.memory())
            busy = (app.cpu() - before) / 4 * 100
    print(f"memory, just opened: {min(idle):.0f} to {max(idle):.0f} MB; processor {busy:.1f}%")

    with App(exe, "--send", QUESTION) as app:
        samples = []
        for _ in range(100):
            time.sleep(0.25)
            samples.append(app.memory())
    print(f"memory, during and after a demo research run: peak {max(samples):.0f} MB, end {samples[-1]:.0f} MB")


if __name__ == "__main__":
    main()
