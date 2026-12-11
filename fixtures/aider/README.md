Synthetic Aider chat history (`.aider.chat.history.md`) following the format written by
aider-chat 0.86.2 (`aider/io.py`, `aider/coders/base_coder.py`; read 2026-12-11). Not captured
from a real install. All content is invented.

Keep the trailing two spaces on `####` and `>` lines: Aider writes them, and the parser uses
them to tell its own lines from markdown in replies. The file includes two runs, a multi-line
prompt, a reasoning block, a SEARCH/REPLACE edit, a fenced line that looks like a prompt, a
usage line whose `Cost:` part wraps onto an unprefixed line (cache write and hit both present),
an answered shell-command confirmation, commands (`/add`, `!cmd`), an error, a tool message that
lost its last line, an empty prompt and a truncated last line.
