# Using the app

## Agents

The sidebar lists your agents. **+** adds one:

- **URL**: an agent already serving AG-UI over HTTP + SSE (optionally with a bearer token).
  The token is kept in the system keychain. If there is none (a Linux desktop without a Secret
  Service, such as GNOME Keyring or KWallet), it is saved in `settings.json`, which only your
  user can read, and the app says so.
- **Launch locally**: `file.py:name` or `module:name`, optionally a uv project folder. The
  app runs `sewana serve … -t stdio` (with `uv run --project` when a project is set),
  keeps it running between messages, and stops it on quit.

Two ways to run an agent:

- **Two commands:** `sewana serve agent.py:graph` in one terminal, then
  `sewana open --connect http://127.0.0.1:8000/`. Use this for agents on another machine
  or in a container, or when you restart the agent often.
- **One command:** `sewana open --launch agent.py:graph`. The app starts the agent over
  stdio and stops it when you quit.

`--send TEXT` also sends a first message.

## Chatting

Enter sends, Shift+Enter adds a line, **Stop** cancels a run. Answers stream as markdown
with tables and highlighted code. Tool calls appear as cards: click one for its arguments
and result. Some tools have richer cards (plans, file writes, edits, subagent tasks).

## Edit, retry and branch

- **Edit** a message with the pencil that appears when you point at it. Enter sends it, Escape
  leaves it as it was.
- **Try again** (the circular arrows under an answer) sends the same message once more.
- **Branch** (next to it) starts a new chat from everything up to that answer.

Editing and trying again keep the old version. **‹ 1 / 2 ›** under the message switches between
them, and each version can be continued. In the sidebar they are one chat, and deleting it
deletes every version.

The agent gets a new thread each time, with the messages and shared state from before that point.
What it did in the outside world is not undone: files it changed stay changed, and tools it runs
again really run again.

## Attach files

Add files with the paperclip button, paste them (screenshots too), or drop them on the chat.
Sewana sends images (PNG, JPEG, GIF, WebP; it converts BMP and TIFF), PDFs, and text files such as
code, CSV or Markdown. A message can carry up to 10 MB, and one text file up to 256 KB.

The agent's model has to be able to read them. Many models read images, fewer read PDFs, and some
have lower size limits; if one refuses, its error appears in the chat. Text files work with every
model, because their content is added to your message as text.

Files are saved in the chat history on your computer and sent to the agent again with every
message in that chat, like the rest of the conversation. If the agent is behind a proxy or on a
cloud service, its limit on request size applies to the whole chat.

## Compare two agents

Point at another agent in the sidebar and press the two-columns button. A new chat opens with your
current agent on the left and that one on the right, and each message you send goes to both.

- When an answer is done, the top of its side shows how long it took, the number of tool calls,
  and the tokens and model if the agent reports them. Time spent waiting for your approval is not
  counted. Both agents run at once, so two on the same computer can slow each other down.
- Approvals are separate: you answer each agent on its own side.
- The next message can be sent once both are done. **Stop** stops both.
- **×** closes one side, and the other continues as a normal chat. Opening another chat or agent
  ends the comparison too, and stops the right side if it is still running.

Both chats are saved, each under its own agent, but not as a pair. To see the panels, or to edit or
retry a message, open one of them on its own.

## Approvals

When the agent pauses for you, the tool card turns amber with **Approve / Reject**. Once
every pending question is answered, the run resumes on the same thread.

## The workspace panel

On the right, tabs appear as the agent uses them: **Plan**, **Files**, **Agents**
(subagents), **State** (other shared state), **Timeline** (runs, steps and tool calls with
durations) and **Events** (everything the agent sent). A plain chat agent shows only the last two.

The timeline shows the tokens each run used when the agent reports them. LangGraph, Deep Agents
and PydanticAI do, if the model provider sends the numbers.

## Inspect, export and replay

**Events** lists the raw [AG-UI](https://docs.ag-ui.com) events with their times. Pieces of one
streamed message share a row. Search looks inside the events, and clicking one shows its JSON.

- **Replay** (▶) plays the chat again as it happened, with long waits shortened. The agent is not
  run. **Stop** ends it.
- **Export** saves the chat to a file, one JSON object per line. The folder button next to *CHATS*
  opens such a file as a new chat, on this computer or someone else's. It also opens what
  `sewana tail … > run.jsonl` saved.

An exported chat contains everything in it: messages, tool arguments and results, files and shared
state. It does not contain the agent's address or token. Look through it before you share it.

## Themes and colours

The palette button at the bottom left opens **Appearance**: light, dark or your system's mode, the
theme, an accent colour for buttons and links, and the text size. Changes show at once.

If a theme or accent colour makes text hard to read, the panel lists where, with the contrast
ratio. 4.5:1 is the usual minimum for normal text.

### Make your own theme

**Open the themes folder** in that panel and save a file there, such as `mine.json`:

```json
{
  "name": "Mine",
  "themes": [
    {
      "mode": "light",
      "colors": {
        "background": "#FFFFFF",
        "foreground": "#10263B",
        "border": "#D5E1EB",
        "muted.background": "#EAF1F7",
        "muted.foreground": "#4F6579",
        "primary.background": "#0F766E",
        "secondary.background": "#DFEAF3"
      }
    },
    {
      "mode": "dark",
      "colors": {
        "background": "#0C1722",
        "foreground": "#E3EDF5",
        "border": "#223446",
        "muted.background": "#152433",
        "muted.foreground": "#9BB0C2",
        "primary.background": "#5EEAD4",
        "secondary.background": "#1B2D3E"
      }
    }
  ]
}
```

Pick it in the panel, then edit and save the file: the app follows. Mistakes, such as a misspelt
colour name, are listed in the panel.

- `muted.foreground` is the grey text, `primary` the main buttons, and `secondary` your messages.
- Other colours are worked out from these. You can set them too, for example
  `sidebar.background`, `link`, `selection.background` or `danger.background`.
- A theme can also set `"font.family"`, `"font.size"`, `"mono_font.family"`, `"mono_font.size"`
  and `"radius"`, next to `"mode"`.
- If a file has only one mode, the other looks like the default theme.
- [The built-in themes](https://github.com/kfuangsung/sewana/tree/main/crates/sewana-app/themes)
  are files of the same kind, to copy from.

## An agent's own look

Whoever serves an agent can give it a logo, an accent colour and a welcome text:

```python
serve(agent, logo="logo.png", accent="#0F766E", welcome="Ask me about orders")
```

or `sewana serve agent.py:graph --logo logo.png --accent "#0F766E" --welcome "Ask me about orders"`.

- The logo is a PNG, JPEG, WebP or GIF of at most 256 KB; square ones look best. The app shows it
  at up to 128 pixels.
- The welcome text is at most 500 characters.
- An agent the app launches itself is loaded from its file, so set its look there:
  `agent = sewana.adapt(graph, logo=Path(__file__).with_name("logo.png"))`. The look appears with
  the first message, and the app remembers it.

**Changing it in the app:** point at the agent in the sidebar and press the palette button. For
each of the three, use the agent's, your own, or none.

**Which colour wins:** one you set for that agent, then a theme or accent colour you picked under
**Appearance**, then the agent's own. The agent's colour only replaces the default look.

## The window

Drag the title bar to move the window; double-click it to maximize. F11 (Ctrl+Cmd+F on
macOS) toggles fullscreen. The window reopens at the size it had when you quit, maximized
if it was. On Linux desktops that draw their own title bars (KDE, for example) Sewana uses
theirs; on GNOME it draws its own, with minimize, maximize and close.

## History

Every conversation is saved to `threads.sqlite3` in the data directory
(`~/.local/share/sewana` on Linux, `~/Library/Application Support/sewana` on macOS,
`%LOCALAPPDATA%\sewana` on Windows; `SEWANA_HOME` overrides). Settings live in
`settings.json` in the config directory.
