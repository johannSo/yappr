# Plugins

A plugin is a program or a script of your own that changes what you dictate
before it's inserted. Yappr gives it the text, and uses what it answers.

## Using one

1. Put the file into `~/.config/yappr/plugins`. "Open the folder" on the Plugins
   page takes you there. The page is in Settings, under Text.
2. Make it executable: `chmod +x ~/.config/yappr/plugins/no-full-stop.sh`
3. Switch it on on the Plugins page.

**A plugin runs with your rights.** It can read everything you dictate and do
whatever you can do on this computer, and nobody has checked it. Read it before
you switch it on. A new file is always off. A file that takes the place of one
that's on, with the same name, stays on.

With several plugins on, each one gets what the one before it made. "Move up"
changes the order.

Two examples are in [examples/plugins](../examples/plugins):

- `no-full-stop.sh`, a shell script, leaves out the full stop at the end.
- `no-fillers.py`, in Python, leaves out words like "um". It shows how to use the
  languages.

## Writing one

| | |
|---|---|
| Text to change | On standard input, in UTF-8, with nothing added. No line break at the end |
| Your answer | On standard output, in UTF-8 |
| Exit status | 0. Anything else means that it didn't work |
| `YAPPR_PLUGIN` | `1`, the version of all this |
| `YAPPR_LANGUAGES` | The languages you speak, best first, such as `de en`. Only one if you chose it under Language in Settings. Can be empty |
| Folder it runs in | The plugins folder, so files next to it are easy to find |

The shortest one:

```bash
#!/bin/sh
tr '[:lower:]' '[:upper:]'
```

- **Nothing to change?** Print the text as it came. An empty answer never deletes
  a text: it counts as a failure.
- **You have 5 seconds,** and all plugins together have 10. A text can also be
  held up by those before it. After 25 seconds it goes on without plugins.
- **Your answer** can have 20,000 bytes, or four times as many as the text if
  that's more. Control characters, such as colours for a terminal, aren't
  allowed. Line breaks and tabs are.
- **Line breaks and tabs** become spaces if Yappr types or pastes the text, because
  they could send a message before it's finished or run a command. With
  "Clipboard only" and with a script of your own they stay. The History keeps them
  too. With "Spoken symbols" on, line breaks stay as well, because then Yappr never
  presses Enter for them. They only become spaces in a terminal. Line breaks at the very end are ignored.
- **One text at a time.** A plugin is started for each text and never runs twice at
  once.
- **What you print on standard error** goes nowhere, so that nothing you dictated
  ends up in a log. To see it, try your plugin in a terminal:

```bash
printf 'Um, hello.' | YAPPR_PLUGIN=1 YAPPR_LANGUAGES='en' ./no-fillers.py
```

There may be more variables one day. The version only changes if something that
works now would stop working.

## If one fails

Your text goes on without it. That happens if a plugin takes too long, crashes,
ends with an error, isn't executable, or prints nothing, gibberish or far too
much. Yappr says which one it was, and the Plugins page shows it until it works
again. Everything the plugin started is stopped.

The History keeps the finished text. If plugins or the clean-up changed it, "Copy
as spoken" has the one without them.

## Which texts go through them

| | |
|---|---|
| What you dictate on this computer | Yes, also if another computer transcribes it |
| "Retry" and "Try again" | Yes |
| What you say into your phone for this computer | Yes |
| What this computer transcribes for another one | No. That one has plugins of its own |
| What you say into your phone for the phone | No |
| `yappr transcribe` | No. It prints what the model heard, and you can send that through any program yourself |
