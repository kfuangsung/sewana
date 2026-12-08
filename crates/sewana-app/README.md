# sewana-app

The Sewana desktop app (binary `sewana`): agents (HTTP URLs, or local agents it launches
over stdio), a thread sidebar backed by SQLite, the chat and the agent workspace panels.

```sh
sewana                                              # open the app
sewana open --connect http://127.0.0.1:8000/        # open on that agent
sewana open --connect URL --send "hello"            # and send a first message
sewana open --launch agent.py:graph                 # start the agent too (one command)
sewana tail http://127.0.0.1:8000/ -m "hi"          # print the live AG-UI stream, no GUI
```

`--no-default-features` builds the headless binary (`tail` only). Part of
[Sewana](https://github.com/kfuangsung/sewana).
