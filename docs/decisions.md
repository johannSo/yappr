# Decisions

What the plan for Yappr 1.0 left open, what was chosen, and why. The first part
lists what the old app could do that this one can't.

## Gone since the old Yappr

Left out on purpose for now:

- "Pause dictation". It was in the menu of the old tray icon, and the new one has
  no menu. Closing the window leaves Yappr running; "Quit" is in Settings.
- The endpoint and plugin for OpenClaw.
- Inserting through `libei`.
- Per-app styles.
- The Catppuccin and Tokyo Night themes. There are others now, see
  [Looks](#looks).

Also missing, because the mockup doesn't have it or nothing needs it any more:

- `--settings`, `--wizard`, `--debug`, `--subscribe`, `--reload`,
  `--print-shortcuts`, `--purge-logs`, `--update-lock`, `--bench`, `--replay`.
  The window, `yappr status` and Settings → Shortcuts take their place.
- Debug recordings of every dictation. Nothing you say is written to a log.
- Capital letters and full stops added by Yappr without asking. Most of the new
  models write them themselves. Whoever wants them can choose them, see "How text
  comes out". The old `trailing_space` isn't taken over.
- Lines for Hyprland's old `.conf` format. Current Hyprland uses Lua.
- X11, which the old one supported in part.
- The old speech models. They are in another format. Their files stay.

The old design documents described code that is gone, so they are gone as well.
They are in the git history before 1.0. `data/` is untouched.

## Dictation

- **Talking again while the last one is still being transcribed** starts a new
  recording at once. The texts are inserted in the order they were spoken.
- **Cancel** throws away the current recording. If there is none, it stops
  everything that isn't at the cursor yet. Text that is being inserted can't be
  stopped halfway.
- **"Try again" in the history** puts the text into the history, not at the
  cursor, because by then the cursor is somewhere else. "Retry" on the pill does
  insert it.
- **Letting go of a combination** ends the recording in whatever order its keys
  go up. Hyprland's plain `release` lines don't manage that, so the ones Yappr
  shows have more options, and remember whether they started something.
  `shortcuts.rs` explains each.
- **A modifier on its own**, such as Right Ctrl, works too. It has to be typed,
  because the window can't tell left from right. AltGr only counts after a
  moment, so it still types.
- **Risky keys**, such as a single letter or Ctrl+C, get a warning and can be
  used anyway. If Omarchy uses a combination itself, the lines free it first.
- **Cancelling** is Shift and the key, or has keys of its own. If Shift is in
  the key already, Ctrl comes on top instead.
- **Pasting** uses Ctrl+Shift+V in terminals and Ctrl+V everywhere else, unless
  you choose the keys yourself. The clipboard is put back afterwards.
- **Shift+Insert** pastes the selection in many terminals and the clipboard in
  other apps, so the text is put into both for a moment, as in Handy.
- **The ways to insert and the tools** are those of Handy. Text only goes to
  their standard input. An old `kwtype` can't read it there, and `ydotool` leaves
  out everything that isn't on a US keyboard, so in these cases Yappr pastes.
- **Another tool only takes over if the one before didn't start.** One that
  failed or hung may have typed half of the text, and trying again would insert
  that half twice. The text goes to the clipboard instead.
- **`wtype` types longer texts in several runs.** It numbers its keys in the order
  the characters appear. Chromium and Electron apps look at the number of anything
  that isn't a plain letter or digit, so the 14th different character was Backspace
  and "später" became "ster". A new run starts counting again.
- **`dotool` and `xdotool`** don't call it a failure when they leave characters
  out. Yappr does, and copies the text.
- **A script of your own** also gets the text on its standard input, unlike in
  Handy. Nothing it prints is logged, and it's stopped after 30 seconds.
- **"Clipboard only"** is Handy's "None". There, the text would be lost without a
  history.
- **The pill** opens a window only while it shows something, so an idle Yappr
  can't be in the way of anything.
- **The tray icon** is the logo, an ear while recording and a brain until the text
  is there. If a new recording starts before that, it's the ear. After a failure
  it's the logo again, because the pill says what happened.
- It looks the same on light and dark bars, since no bar says which one it is. A
  click opens the window. Without a tray, nothing is missing but the icon.
- **If the desktop goes away**, for example when you log out with lingering on,
  the process starts itself again without a window. GPUI can't move from one
  desktop to the next.
- A recording can be at most 30 minutes, also from the settings file, because
  that is what a sharing computer accepts.
- **A recording is in a file from its first moment,** as on the phone, because the
  computer or Yappr can stop at any time. The file goes away once the text is at
  the cursor or in the history, also with the history off. What is left over at
  the next start goes into the history as a failed dictation, never to the
  cursor. After a power cut the last seconds may be missing: nothing forces them
  onto the disk.
- **One thread writes the history** (`keeper.rs`). A full disk or a history that
  another program has locked doesn't hold up the text. What couldn't be saved is
  tried again every 10 seconds.
- **A damaged history is set aside** as `yappr-damaged.db`, and the recordings are
  taken over into a new one. Emptying the history deletes the damaged one too.
- **If the history can't be opened at all,** Yappr starts without it and looks for
  it every 10 seconds. No update is installed meanwhile: it needs a copy first.
- **An engine that crashes** fails only the dictation it was working on, as long as
  the crash can be caught. One that ends the whole program leaves the recording in
  its file.
- **An engine that is stuck** can't be stopped, only left alone. After 3 minutes
  plus 20 times the length of the recording another one takes over, on the
  processor until Yappr is restarted, because graphics drivers are the likely
  reason. Its memory stays taken until then. The limit is generous: giving up on a
  slow engine that works would be worse.
- **A microphone that doesn't close** within 25 seconds is no longer waited for. The
  text comes from what it has heard so far.
- **A microphone that delivers nothing** while someone holds the key for 1.5 seconds
  or longer gets a notice. One that delivers silence doesn't: it may be muted, or
  nobody spoke.
- **Pausing music and videos** is off at first. Players are reached through MPRIS
  on the session's D-Bus, only with "Pause" and "Play" and never with
  "PlayPause", which can start something. It never asks what is playing.
- The music goes on once the microphone is closed, so that it isn't recorded.
  It doesn't wait for the text.
- Whoever is started, stopped or closed during a recording is left alone
  afterwards. In the first second, a player that says it plays is taken for one
  that is slow to pause.
- A player has a second to answer, and nobody waits for it: not the recording,
  not the text, not the other players. Quitting waits half a second for the
  music to be back.
- If a browser speaks for itself, its Plasma helper isn't told as well.

## Plugins

- **A plugin is a program, not a library:** the text goes in, the changed one
  comes out. Any language will do, and whatever goes wrong stays outside Yappr.
  There is no store, nothing is downloaded, and none can change the window.
- **New ones are off.** The settings only list the names of those that are on, so
  a new file can't switch itself on. A changed file with the same name stays on:
  whoever can write there can already run programs as you.
- **They come last,** after everything that Yappr changes itself. They run once for
  each text, on the computer whose user switched them on, so nobody else can start
  them from outside.
- **What another computer or a phone gets has no plugins of this one.** They
  belong to the person, not to the model. What a phone sends to this computer's
  cursor does go through them, because it ends up in this user's apps.
- **An audio file has none either.** It's mostly what someone else said.
- **`yappr transcribe` has none.** It prints what the model heard, also without
  the vocabulary, and a pipe does the same.
- **One thread runs them all,** one text after another, so a plugin with a file of
  its own never meets itself. The hub waits for nothing. Without plugins a text
  doesn't even go there.
- **5 seconds each, 10 together, and none later than 25 after the text was
  ready.** A phone waits 45 seconds for its text to be typed.
- **An empty answer counts as a failure.** A plugin that forgot to print looks the
  same as one that means it, and guessing wrong would lose what was said.
- **A plugin that fails stays on.** The next text may work, for instance once the
  network is back. The pill names it each time.
- **Stopping one stops everything it started.** Its process group isn't enough,
  because a program can leave that. All carry a variable that Yappr looks for in
  `/proc`. Whoever removes it on purpose gets away. If a plugin answers properly,
  what it left running may go on.
- **It only learns the languages** besides the text. The app that is being typed
  into isn't known on every desktop, and may be another one by the time the text
  is there. More variables can be added later.
- **What it prints as an error goes nowhere,** because it could quote the text. The
  log has the plugin's name and what went wrong.
- **Line breaks and tabs from a plugin become spaces** wherever Yappr presses
  keys. They could send a message or run a command. The clipboard alone, a script
  of your own and the History get them. With spoken symbols on, only tabs become
  spaces: the line breaks may have been spoken, and [are never
  Enter](#symbols-and-numbers) then.
- **The History keeps the finished text,** and [the original](#clean-up) if it was
  another. If you quit while a plugin works, the text from before is saved.

## Clean-up

- **The model is Utter's Qwen3 1.7B** (`hpal007/utter-dictation-cleanup-GGUF`,
  Apache 2.0, Q6_K, 1.4 GB), with a short task of our own instead of the one it was
  trained with: as good in English, better in German, and quicker to read. Seven
  models did the same 32 English and 32 German sentences with fillers, corrections,
  numbers, names and wrong grammar. "Good" means that everything that has to be
  there is, and everything that has to go is gone. On an i7-10510U, with llama.cpp:

  | Model | English | German | Typical sentence |
  |---|---|---|---|
  | **Utter 1.7B, our task** | 28 | 29 | 2.2 s |
  | Utter 1.7B, its own task | 29 | 27 | 2.5 s |
  | liangyue36's dictation-polish 1.7B | 28 | 28 | 2.8 s |
  | Herald 1.7B | 25 | 26 | 3.0 s |
  | S1-mini, for German as well (`de-v3`) | 24 | 24 | 0.5 s |
  | S1-mini | 25 | 24 | 0.6 s |
  | liangyue36's dictation-polish 0.6B | 23 | 22 | 1.2 s |
  | Qwen3.5 0.8B, not trained for it | 17 | 20 | 3.4 s |
  | Qwen3 1.7B, not trained for it | 10 | 27 | 1.5 s |

- **In Yappr itself** a typical sentence takes 1.1 s on that laptop, nine in ten take
  less than 1.8 s, and 180 words take 13 to 22 s. The model is loaded in 2 to 5 s and
  needs 1.6 GB, most of which the system can drop. Of those 64 answers and two long
  ones, the check used 60 as they were, put a word back in three, and refused three
  that had left something out.
- **S1-mini, which the old Yappr had,** is four times as fast, but fixes no grammar,
  leaves "Ähm" at the start, and made 11 out of "zwölf" and "Sie" out of "du". The
  models that weren't trained for it answer, translate and write poems. liangyue36's
  makes lists and leaves out halves of sentences.
- **The model runs in a process of its own,** which is this program with a hidden
  command. A crash, a hang or too little memory there costs one text its clean-up
  and nothing else. It ends with Yappr, and is the first to go if the system runs
  out of memory.
- **There is no llama.cpp in here.** It brings another version of ggml than the
  speech engine, with the same names. `clean_up/qwen.cpp` only knows this one kind of
  model and runs on the engine's ggml, so the modules for each processor count for
  it as well, and packages need nothing new.
- **On the processor only.** The graphics memory belongs to the speech model.
- **Nobody trusts the answer.** `clean_up/check.rs` compares it with what was said,
  word by word and each sentence alone. Only fillers, small words, repetitions and
  what was corrected may go. Only small words and other forms of spoken ones may be
  new. Numbers count by their value. Names, addresses, who is meant, "not" and
  questions have to stay. A sentence that fails stays as it was spoken, and the
  others are still used. When in doubt it refuses, so sometimes a good answer isn't
  used.
- **A phrase that a speech model repeats over and over** is still taken out for
  everyone, with clean-up or without. That is `repetition.rs`, which needs no model.
- **What looks like an instruction is only text.** The model could still fall for it.
  Then its answer has other words, and isn't used.
- **It comes first,** before the vocabulary, and before everything else that changes a
  text: the model was trained with what speech models write, and what comes later
  has the last word. The vocabulary also corrects what the model writes.
- **Who has it:** dictations here, those a paired computer transcribed, "Try again",
  "Retry", the trial in setup, and what a phone types on this computer. Always on the
  computer whose user turned it on, and once.
- **Who doesn't:** a computer that only transcribes for another, or it would happen
  twice or against the other's wishes. Text that stays on the phone, which has no
  such setting. An audio file, which is mostly what someone else said. `yappr
  transcribe`, which leaves out the vocabulary as well, because it shows what a model
  hears.
- **Under four words** there is nothing to clean up. Other languages than English and
  German stay as they are, because the check can't judge them. Long texts go to the
  model in pieces of whole sentences up to 60 words, never across a line break. A
  sentence with more than 150 words stays as it was spoken.
- **5 seconds and 0.2 more per word,** 30 at most, and 15 for a phone, which waits 45
  seconds including the typing. What is done by then is used, and the rest stays as
  it was spoken. After two failures in a row the texts go straight to the cursor for
  10 minutes, so that a slow computer doesn't make everyone wait each time. A model
  that was only slow to load goes on loading and is there for the second one.
- **The helper starts when you begin to speak,** so the model is loaded by the time
  the text comes. It's released together with the speech model, after
  `unload_model_after_seconds`.
- **The original in the History** is what would have been inserted without clean-up
  and without [plugins](#plugins). There is only one of them, closest to what was
  said, because that is what someone looks for when a text is wrong. It's an extra
  column that older versions don't mind, so the database keeps its number.
- **The model isn't on the Models page.** That list is Handy's and is about speech.
  The file lies in the same folder and is checked in the same way.

## Live text

- **The finished text always comes from the whole recording,** exactly as without
  live text, and only that is checked against the vocabulary, inserted and saved.
  Parakeet Unified got 5 to 8 % of the words wrong that way, and 10 % while writing
  along. With Nemotron Streaming both were about the same, but one rule for all
  models is easier to rely on.
- **It's on at first.** It does nothing with a model that can't write along. With
  one that can, a laptop with four cores from 2019 keeps up easily, on the
  processor and on its small graphics card. In whole dictations the finished text
  came 0.03 seconds later. At worst it's as long as the engine still needs for the
  piece it has begun, which was never more than 0.9 seconds.
- **Everything else goes first.** Live text is the least important thing the one
  engine does, except for measuring. When a dictation is over, another one waits,
  or a paired computer or "Try again" needs the engine, it's stopped and goes on
  afterwards. The engine first finishes the piece of speech it has begun, which is
  less than a second of work. After more than 5 seconds of waiting, live text
  leaves out what was said meanwhile and shows "…".
- **If it's more than 3 seconds behind** and doesn't catch up within 5, or works
  on one piece for 5 seconds, it goes away without a word. The same if the engine
  is busy for more than 90 % of the time, because then whoever lets go of the key
  waits for it. After two dictations in a row like that, or if it fails twice,
  this model isn't asked again until Yappr restarts. An engine that doesn't stop
  within 30 seconds is stuck and replaced. The recording doesn't depend on any of
  it.
- **Unfinished words are only in memory** and only on the pill. They aren't in the
  log, not even in a report of an error, and `yappr status` doesn't show them.
- **Parakeet Unified and its relatives look back 1.6 seconds instead of 5.6.**
  They read all of that again for every second of speech. On the laptop's graphics
  card that took longer than speaking, and the finished text came 1.3 seconds
  later. Live text got no worse in short dictations. In one of 80 seconds, 10 % of
  the words were wrong instead of 4 %, which is fine for words that are only shown.
- **Nothing is heard before someone speaks.** The detector for silence waits for
  the first word, because models make something up when nobody says anything. They
  get 0.8 seconds before it: with 0.4, "Die Mitglieder" came out in Cyrillic.
- **Models get slower or forget** when a stream is long, if they have a limit.
  They begin anew in a pause after 20 seconds, or after 40 without one.
- **The last word and what the model may still change are grey.** Models promise
  words and change them anyway, mostly a comma or a capital. That is taken over,
  but a word that sounds different is grey again.
- **Two lines that fill up,** and a full one moves up. The pill keeps its size and
  place, so nothing jumps with every word. The upper line never comes back down.
- **Only with the model of this computer.** Another computer would have to send
  unfinished words over the network, which older versions don't know, and spend
  its one engine on someone who is still speaking. The phone and GNOME, which has
  no pill, don't have it either.

## How text comes out

- **A text changes in this order:** [clean-up](#clean-up), `output::write`, and last
  the [plugins](#plugins). Each happens once per text, on the computer that writes
  it. `app/clean_up.rs` is where every text comes in.
- **`output::write` is all that has fixed rules:** first
  [symbols and numbers](#symbols-and-numbers) with the vocabulary, then
  `output::shape`. That one comes after everything that looks at words, because
  a text in small letters or without its full stop is harder to read for other
  rules. A text that has to stay exactly as it is doesn't go through it.
- **Who has it:** dictations here, those a paired computer transcribed, "Try
  again", "Retry", the trial in setup, and what a phone types on this computer. The
  history has the text as it was written.
- **Who doesn't:** the computer that only transcribes for another, or it would
  happen twice or against the other's wishes. Text that stays on the phone, which
  has no such setting. An audio file, which is mostly what someone else said, so
  it only gets the vocabulary. `yappr transcribe`, which leaves out that as well,
  because it shows what a model hears.
- **From Hex** come the words to leave out and the small letters. Its replacements
  were here already. "Remove punctuation" isn't, because it turns "don't" into
  "dont" and breaks "3.5" and every address. The capital at the start, the full stop
  and the space aren't in Hex. Models differ in the first two, and without the space
  two dictations in a row stick together.
- **Everything is off at first,** so nobody's text changes with an update.
- **"Um" and "er" only go from English,** because they are words in German. The small
  words of the sentence tell, then those of the whole text. If there are none, only
  "Um, okay" counts as English, with nothing before it and a pause after it. In
  2.8 million sentences from Tatoeba no German "um" was lost. "er" isn't in the list
  at first.
- **"Ummm" is an "um",** but "UM" isn't. "Say “um” less often" keeps it.
- **A comma goes with its filler** unless the sentence may need it: "I, um, think" is
  "I think", and "apples, um, pears" stays a list.
- **A text of only fillers stays as heard.** "Hm." can be an answer, nothing that was
  said gets lost, and a phone that hears "typed" is told the truth.
- **Small letters are for everything,** also for words from the vocabulary. Only
  addresses, paths, file names and names from code keep theirs, because they would
  lead somewhere else. A capital at the start leaves "iPhone" and words from the
  vocabulary alone.
- **"Never" takes one full stop away.** "?", "!" and "…" say something, and "a.m." and
  "usw." need theirs. "Always" adds none after an address, a comma or an emoji.
- **No space comes after a line break.** It would start the next line.

## Symbols and numbers

- **`spoken::finish` does them in this order:** the vocabulary, then symbols, then
  numbers. So a replacement can repair a misheard "at sign", and a number next to a
  bracket is still a number. Names from the vocabulary keep their numbers.
- **The same texts have them** as in [How text comes out](#how-text-comes-out). The
  phone has a keyboard for symbols and no such setting.
- **When in doubt, the words stay.** The names are ordinary words, so their
  neighbours decide: an article, a verb or "of" next to "new line" means someone
  talks about one. Of 2.8 million English and German sentences from Tatoeba, spoken
  symbols change four. The numbers were tried on 85,000 of them. "Unterstrich" with
  a small letter is the past of "unterstreichen".
- **Punctuation that a model puts around a name goes away:** "Hello. New line. How
  are you?" is "Hello." and "How are you?" on two lines. After a line break a
  capital follows only if a sentence ended or the model wrote one.
- **"joni at sign example dot com" is joni@example.com,** in small letters even if
  the model wrote "Joni". "at" alone never becomes "@", in neither language, because
  "at example.com" is ordinary English. "dot" needs a known ending after it, such as
  com, de or md, unless there is an at sign before it. "net", "app" and "log" aren't
  among them, because they are words. Without an address, "at sign Joni" is "@Joni".
- **A slash joins** what is around it. At the start of a path, as in "cd slash
  home", a space comes before it.
- **Enter is never pressed for a spoken line break.** It sends the message in most
  chats and runs the line in a terminal. Pasted, a line break is only a character.
  So such a text is pasted with Ctrl+V, even if "Typing" was chosen, and with GNOME
  it goes into the field as it is. Shift+Enter isn't used: some apps don't know it,
  and in a terminal it's Enter.
- **Terminals get a space instead,** because not all of them ask before they run
  what is pasted. So does an app that Yappr can't name, as on KDE and X11, unless it
  is pasted with Ctrl+V, which terminals don't do. "New line" alone inserts nothing
  there.
- A phone's text always arrives on one line, as before. Nobody there sees the app.
  "New line" alone arrives as these words, because the phone says "typed". The space
  after the text stays, there and in a terminal.
- A script and "Clipboard only" get the line breaks, because nothing is pressed.
- With spoken symbols off, line breaks go the same way as before.
- **Numbers look at the language of the sentence,** by its small words, and only
  change English and German that you speak. Other languages share words like "elf",
  "six" and "ten".
- **As digits:** also "a hundred and five" (but not "a hundred" alone),
  "dreiundzwanzig", "three point five" and "seven thirty pm". "seven thirty" alone
  may be a time, a price or two numbers and stays, like "one of them", "a day or
  two", ordinals and fractions.
- **As words:** whole numbers up to 100. Whatever has a unit, is a date or a time, or
  counts pages, rooms and versions keeps its digits, as in a book.
- Numbers that belong together change together: never "between five and 6".

## GNOME

- **Text goes into the focused field through AT-SPI first,** then by pasting with
  the keyboard of the RemoteDesktop portal, then it stays on the clipboard. The
  next way is only tried if the one before certainly did nothing. If an app
  doesn't answer, or says yes and the text doesn't show up, the text is copied
  and nothing else is tried.
- **The portal's keyboard only pastes.** Mutter leaves out letters that aren't on
  the current keyboard layout, without an error.
- **The clipboard isn't put back after pasting there.** GNOME never says whether a
  paste worked, for example with a keyboard layout that has no V. So the text can
  still be found.
- **Keys you chose yourself** are pressed with the same keyboard. For Shift+Insert
  the text is put into the selection as well, as on other desktops.
- If something is selected, Yappr pastes, because AT-SPI would insert next to the
  selection instead of replacing it. If two apps say they have the keyboard,
  neither gets the text through AT-SPI.
- **Accessibility isn't turned on by Yappr.** It shows the line that does it. While
  it's off, Yappr doesn't look at other apps at all.
- **The key belongs to GNOME** once it has been granted, and can only be changed
  there. Yappr asks for it when you click, never by itself. The key that cancels
  comes with it.
- **No pill.** A normal window on GNOME can take the keyboard, and the text would
  end up in it. Problems become notifications.
- The keyboard's session is opened for each paste and closed after it, or GNOME
  would show that the screen is being controlled all the time. If you allow it
  without letting GNOME remember, it stays open until Yappr quits.
- The answers are in `~/.local/state/yappr/gnome.json`.

## Models

- **`dynamic-backends`** builds one engine module per kind of processor and
  picks the best at runtime. This is how one build works without AVX and still
  uses AVX2. Checked with an emulated processor of each kind.
- Whisper and similar models get at most the length they allow. Longer
  recordings are cut at pauses.
- The "Small" filter shows models up to 550 MB.
- A model stays in the list to download while one of your computers doesn't have
  it. The one in use has no delete button.
- For models that may not be used for work, Yappr suggests a free relative. You
  can still download the other one.
- The grades from A to F have the limits of Handy's `@handy-computer/models`
  0.5.0, with plus and minus, so both apps say the same. They come from the same
  measurements as the recommendation but don't change it. The window shows only
  letters and words, no percentages. More than five languages share one grade,
  from the geometric mean of their mistakes.
- The estimate for your hardware compares cores, clock speed and instruction set
  with the computer in Handy's benchmark. For graphics cards, it knows the big
  families. Once a model is installed, it's measured.

## Audio files

- **The text isn't put into the History,** whatever its settings say, and neither is
  the sound. It's usually what someone else said, and the file is still there. It's
  in the window until someone closes it, opens another file or quits Yappr. It's
  never typed, because nobody knows where the cursor is by then.
- **Symphonia and `symphonia-opus` read the files.** Both are Rust without C, so
  there is nothing to install or to put into the packages. Both are under the MPL 2.0,
  which fits as long as their own files stay unchanged. Symphonia's `opt-simd` would
  use AVX, so it's off. It has no Opus itself, which is what WhatsApp uses.
- `symphonia-opus` is young. Its sound was compared with that of `libopus`: the
  difference is 135 dB below the sound or less. It has no unsafe code, so a damaged
  file can't do more than stop it, and that is caught. `libopus` would have been a
  second thing to compile in C.
- **What is in the file counts, not its name.** Files saved from a chat often have
  the wrong one.
- **A file goes to the model in pieces of up to 30 seconds,** cut where it's quiet.
  That gives the bar something to show, and only one piece starts over when someone
  dictates.
- **A dictation interrupts a file.** The worker stops the piece it's on and does it
  again afterwards. This also counts for files of paired computers. One with an older
  Yappr finishes the piece first.
- Two hours is the most in the window. The sound waits in memory, 2 MB for each
  minute. `yappr transcribe` has no limit.
- An update that nobody asked for waits as long as a file is open, or its text would
  be gone.
- One file at a time, so that it's always clear which text belongs to which.

## Several computers

- Every message is JSON, and audio is sent as raw samples. Both sides say which
  version of this they speak. One version apart works.
- **Limits of a sharing computer:** 10 seconds to sign in, 32 callers that
  haven't yet and 8 of them per address, 2 connections per paired computer,
  8 recordings at once and an hour of sound together per connection, 30
  minutes per recording, 256 KiB per message. Of the 16 places in the queue, 4
  are kept for the computer's own dictations.
- Wrong codes are limited to 8 per address in 5 minutes and 40 in total. Wrong
  tokens aren't: they can't be guessed, and a computer that was removed keeps
  trying its old one, which would lock it out of pairing again.
- Someone in your network can still keep new connections out by calling all the
  time. Nothing they send is used, and open connections stay.
- Only one pairing code is valid at a time, and only while Yappr runs. It has a
  checksum, so a typo is recognised without asking anyone.
- **The code contains up to four IP addresses and no name.** Many networks and
  phones can't look up `name.local`, or need seconds for it. Without a network
  there is no code. `name.local` is learned while connected, like later addresses,
  to find a paired computer again when the router gave it another address.
- While the name of a computer is still being looked up, addresses that failed are
  tried again. A lookup can take longer than a dictation waits.
- A client answers a lost connection within 12 seconds. A dictation gives up on
  connecting after 2 seconds, and waits 60 seconds plus ten times its length for
  the text.
- If the connection ends three times over the same finished recording, it's given
  up. The recording may be what crashes the other computer, and it would be sent
  again forever.
- **Who transcribes is a list,** and this computer is an entry like the others. The
  desktop and the phone each have their own and go down it by the same rules, in
  `yappr-link/src/order.rs`. The next one gets the whole recording if one is off,
  can't be reached, has no model, is full or fails. A recording that is too long
  for one isn't passed on, because it would be for the others too.
- **Whoever is known to be off is skipped at once,** and the pill says who does it
  instead. Every dictation begins at the top again, and those that are off are
  looked for right then. If one goes off while someone speaks, the next one gets
  what was said so far and listens along, so its model is loaded by the end.
- **Everyone gets a recording once at most.** So it always ends, also with one that
  crashes whoever gets it. It isn't given back to a slow one either. "Try again"
  begins a new round. An answer only counts if it comes from the one that has the
  recording now, so a late one changes nothing.
- **Only whoever made a recording passes it on.** A computer that is asked by
  another one does it itself, whatever its own list says. Otherwise two could send
  it back and forth.
- **On but stuck:** while another one is certainly there, the wait for the text is
  shorter. It ends 20 seconds after the computer was asked or 8 seconds after the
  end of the recording, whichever is later, plus three times as long as the work
  should take, plus a tenth of the recording's length.
  - 20 seconds load even a big model from a slow disk. Loading begins when someone
    starts to speak, so after a longer dictation it's long over. Then 8 seconds are
    left for the last sound, a short queue and the answer.
  - How long the work should take is known from the speed each computer measured
    with its model. Three times that leaves room for a computer that is busy with
    something else. Without a measurement it counts as fast as speaking, which is
    slow for Yappr, and nothing counts as slower than 0.3 times that.
  - The tenth is for a network that carries sound only ten times as fast as it's
    spoken.
  - For 10 seconds of speech and a computer that is 20 times as fast, that is 13 to
    23 seconds instead of 160. Without a measurement it's 41 to 51.
  - If nobody else is there, nothing is won by giving up, and the long wait stays.
  - The next dictation asks the stuck one again. It may have been stuck only once,
    and remembering it would keep a good computer out without anyone knowing why.
- **The old settings stay right.** Yappr up to 1.4 only knows `transcribe_on` and
  `step_in`. Both are still written, from the list: its first entry, and whether
  this computer is in it. An older version leaves the list out when it saves, and
  then the next update makes it from the two again. So what was changed last
  counts, whichever version did it.
- An empty list means this computer. That is how someone without another computer
  had `step_in` off.
- A computer that is added is the first choice, as before. One that is used again
  goes to the end, but before this computer if that is the last resort.

## Container

- **It's the same program,** started with `yappr serve --foreground`. There is
  still no separate server version: that would be a second build to test, and all
  it could leave out is the window, which costs nothing while nobody opens it. The
  image leaves out what the window and the microphone need from a system instead.
- `serve --foreground` never looks for a desktop, doesn't update itself, and ends
  with an error if it can't share or if another Yappr uses the same files.
  Something that restarts it, such as Docker, then sees that. It listens for the
  signal to stop, because the first program in a container isn't stopped by it
  otherwise.
- **`YAPPR_ADDRESS` says how others reach it.** With a mapped port, a container only
  knows an address that exists on its own computer, and asking someone on the
  internet for the right one is out of the question. Such addresses are recognised
  by the driver of their network card, `veth`, and left out. If none is left, there
  is no code but an explanation, because a code with a wrong address only looks as
  if it worked. With the host's network, a macvlan or Podman's pasta, the container
  has real addresses and uses them.
- It takes IP addresses and no names, for the same reasons as the code, and one port
  for all of them, because the code has room for one.
- Paired computers also learn `name.local` and the addresses from `YAPPR_ADDRESS`
  while connected. So the container should be called what its computer is called.
- **Everything is in one volume,** the runtime folder too. The lock in there keeps a
  second container away from the same files.
- **The image has no system in it:** no shell, no package manager, only the program
  and the libraries it's linked to, collected from Debian. `collect.sh` says which.
  The drivers for AMD and Intel are most of its size, since AMD's needs LLVM.
  `llvmpipe` is left out, so without a card the processor does the work.
- It runs as user 1000, needs no capabilities and writes only to the volume.
- The health check asks Yappr itself. A missing model doesn't count as ill, because
  starting again wouldn't help.
- With a mapped port, Docker or Podman may show every caller as the same address.
  The limits per address then count for all of them together. Paired computers that
  are connected don't notice.
- The release builds the image from the package for Ubuntu, so it's the program
  that was tried there. `latest` follows once the release is published. No other job
  waits for the image. The checks for a pull request build it from the program they
  have already compiled.

## Phone

- **It started as a copy of the author's Handy-Mobile** and kept how its bubble
  and keyboard work. What it says to the computer is Yappr's own protocol, so the
  computer needs no second open port.
- **Everything it decides is in `yappr-phone`,** without Android, so that it can be
  tested together with the real program. App, keyboard, bubble and tile run in one
  process and share one connection to each computer.
- **The phone is connected to all its computers at once** while it's in use. So it
  knows who is there and doesn't have to wait for one that is off.
- **Any computer may transcribe, only the chosen one types.** Who transcribes is a
  list as on the desktop, and choosing a cursor doesn't change it: the quick
  computer stays first, wherever the text goes. Text for a cursor never goes to
  another computer, because someone else may sit there. It's copied on the phone.
  Which cursor is meant is settled when speaking starts.
- Before there was a list, the chosen computer was asked first and then the others
  as they were paired. That is what the list starts with.
- A computer that was just paired is the chosen one, and first in the list. If the
  chosen one is forgotten, text stays on the phone until someone chooses another.
  If the last one in the list is forgotten, the others are used although they were
  left out. That is better than nobody.
- **A second tap on stop does nothing.** It used to throw the dictation away, and
  fingers do tap twice. In the bubble only holding it does that, and longer than
  it takes to start. In the app the cross isn't next to the button: it appeared
  under the finger that had just started, and took the tap for stop. For half a
  second after stop a tap doesn't start anything new either, in case the text is
  faster than the finger.
- **A recording is in a file from its first moment** and only goes away once its
  text is saved, because Android may end the app at any time. One that was cut
  off that way waits in the History. If there was no space for a moment, the file
  is written again from memory when the recording ends or fails.
- **Text for the computer comes to the phone first.** Only then does the phone ask
  the computer to type it, once. If the answer gets lost, the text may be there or
  not, so it's copied on the phone and the phone says to look. The computer also
  ignores a text it had already.
- **Typing is off until someone turns it on,** for each phone. Line breaks become
  spaces, because in a terminal they would run a command.
- **A locked screen** is asked about in each desktop's own way, since programs that
  lock Hyprland don't tell logind. If a desktop doesn't answer, that counts as
  locked. On others, such as Sway, Yappr looks for the known programs that lock.
- The connections end 20 seconds after the app, keyboard, bubble or tile's note is
  gone.
- **A note from the tile only goes into the History,** whatever the Dictation page
  is set to. Nobody chose a cursor for it, and the one there is may be in a chat.
  It isn't copied either, because it would replace what someone just copied. It's
  kept with "Keep a history" off too: it is nowhere else.
- **An activity nobody sees starts the note.** From Android 11 on, a service only
  gets the microphone if the app was on the screen when it started, and Android's
  rules don't name tiles as an exception. Android 11 and 17 do make one, but only
  for 15 seconds after the tap, and unlocking can take longer. The activity is gone
  after a moment and leaves the keyboard underneath open, except on Android 8 in
  apps that don't make room for it. It's the same way on every version.
- **The tile only records if notifications are allowed.** The notification is what
  says that Yappr listens while other apps are on the screen, and it has "Throw
  away". It pops up once Quick Settings are closed, comes back if someone swipes it
  away, and never says what was said.
- **A locked phone has to be unlocked before the tile listens,** so that whoever
  finds it can't use it to listen. Stopping works without, and "Throw away" doesn't
  from Android 12 on, in case it happens in a pocket.
- **A second tap on the tile does nothing** for half a second after a note began or
  ended. Once it's being written, the notification has no buttons, because "Throw
  away" would be where "Done" just was.
- **The tile doesn't need a computer that is on,** only one that is paired. If the
  computer said that it doesn't know the phone any more, that counts until they're
  paired again, also while it's off. Then the tile leads to the app, which says so.
- There's no widget for the home screen. The tile is in reach from every app.
- **Off in the app's Settings means off in Android.** The bubble gives back its
  access instead of only hiding, so Android has to allow it again. No app may turn
  off a keyboard, so Yappr hides its own from Android, which remembers that it was
  allowed. While it's off, it isn't in Android's list of keyboards.
- **The keyboard's bar shows the dots, and the keys stay.** The check mark is where
  the microphone was and the cross at the other end, for the same reason as in the
  app. A text that arrives in the middle of a word goes behind it, and that word
  stays as it was typed.
- **What a key does is decided in Rust,** in `yappr-phone/src/typing`, so that whole
  sentences can be typed in a test. Kotlin gets a list of edits.
- **The words are those of Android's own keyboard, corrected with sentences.** They
  are text that can be read and compared. Their German list lacks nearly all words
  that begin with an umlaut, second spellings such as Essen, and how people write to
  each other: "ich" was rarer than "Band". `scripts/words.py` counts 5 million
  sentences of Tatoeba and Common Voice, which may be used freely, and also which
  word follows which. Word lists with a share-alike licence were left out.
- **A word that exists is only corrected if another one is far likelier** after the
  words before, and the finger nearly hit it. Two German words in one may be a word,
  the likelier the more common both are.
- **The next word can still change the one before.** "Ill" may be right until "call"
  follows. Then both are looked at together, the bar shows both, and Delete brings
  both back. Only the last word is, never one that someone picked or put back, and
  only where the field says what is in it.
- **Pairs and threes of words, and no neural network.** The lists add about 6 MB to
  the download. Twice as many made hardly a difference, and all threes together
  brought 0.2 points, so a network wouldn't have changed much either.
- **An unknown word is only corrected if the other one is likelier than a new word
  with these letters.** So names and slang stay, and more so with a capital.
- **What the finger nearly hit counts,** not only which key it was.
- **A new word has to be typed three times** until it's suggested, because the first
  times it could be a slip. Undoing a correction counts at once.
- **Nothing is learned from dictations,** nor from passwords, addresses and private
  tabs. The file has no times in it, and what is rare is forgotten first.
- **The bar says that there is something to paste, not what.** The clipboard is only
  read when someone taps it. Whoever turns on "Keep what I copy" wants it read. Then
  it's kept in memory for an hour, and only what is pinned is written down. What an
  app marks as private never is, nor what comes from a private tab.
- **Only words added on purpose are shared with computers,** never what was learned
  from typing. Both sides say what they have, so a deleted word doesn't come back
  from a computer that was off. Whoever pairs a phone lets it change these words.
- **With two languages, the first few words decide which one it is.** Each word is
  more or less likely in each of them, unknown ones by their letters. A language
  that is hardly possible any more is ruled out: nothing of it is suggested or
  corrected into. Its words still aren't mistakes, so a Meeting stays one. A single
  borrowed word changes nothing, but several do, and a new sentence may be in the
  other language.
- **A new text likely goes on in the language of the last one in the same app.** Only
  the app and the language are written down, never a word of it, and nothing in
  private tabs. Which chat it is, Android doesn't say.
- **The German list has English words such as "who".** What is far more common in the
  language that was ruled out is left out too.
- **Changes to this are measured,** not guessed: `examples/how_well.rs` types
  sentences that the lists were not made from, with shaky fingers, and counts what
  comes out wrong.
- **The globe's choice also counts for speaking into the keyboard,** and only there.
  One language is told to the computer as it is, since someone just chose it. With
  both, the languages from the settings count too. The keys stay with both, so
  whoever wants QWERTZ for it chooses German first.
- **Words that sound alike are only offered for what was spoken,** because only there
  is that the usual mistake. Nothing is changed by itself. The last five spoken texts
  are kept in memory for it.
- **Another keyboard's microphone reaches Yappr in two ways.** Most change to an
  input method that is made for speaking: Yappr Voice. SwiftKey asks Android for any
  app that takes speech. How each does it was read in its source: HeliBoard,
  OpenBoard, FlorisBoard, AnySoftKeyboard, Unexpected Keyboard, Fossify Keyboard,
  Thumb-Key and Fcitx 5. SwiftKey 9.10 and Samsung's 5.9 were taken apart. For
  Android's old keyboard it's what FUTO Voice Input says. Gboard's button asks for
  its own microphone and offers no other app, and Samsung's offers Samsung, Google
  or none.
- **There is no `RecognitionService`,** Android's third way. None of these keyboards
  lets you choose one: SwiftKey only calls Google's by name. It also has no window,
  so nobody would see that Yappr listens.
- **Yappr Voice is an input method of its own,** not part of Yappr's keyboard. So it
  can be on while the keyboard is off. The keyboard no longer says that it's for
  speaking, or FlorisBoard could open the keys instead.
- **Google's own voice input wins if it's on.** Android and SwiftKey look for it
  first. Yappr can't change that, so its page says to turn it off.
- **"Answer other apps" is off until someone turns it on.** Otherwise Android would
  ask everyone with Yappr which app to use for speech, and any app could open it.
- **An app can't get at the microphone through Yappr.** Without the permission
  itself, it only gets Yappr's window, and someone has to tap there. Yappr listens
  only while its window is in front, and names the app. The app gets the text of
  this one recording and nothing else. If no app waits for a text, the window closes
  at once.
- **Whoever leaves while it listens finds the text on the clipboard.** The app is
  told that it was cancelled. Only the cross throws the recording away.
- **SwiftKey doesn't say that a field is for a password,** and offers its microphone
  there too. Yappr can't refuse what it doesn't know, so the page warns. Yappr Voice
  sees the field and refuses.
- **The language that the other app asks for is ignored.** It's the keyboard's
  guess. The languages from Yappr's settings count, as in the bubble.
- **A password manager's suggestions are drawn by Android.** The keyboard only gives
  them room and never sees what they say.
- **A shared voice message only goes into the History,** the same way as "Try
  again". Someone else spoke it and nobody chose a cursor, so it's never typed or
  copied by itself, whatever is chosen on the Dictation page.
- **It may be 30 minutes long,** not 5 like a dictation: nobody forgot to stop, and
  it's what a computer accepts. A file that says it's longer is refused before it's
  decoded.
- **A shared file that is too long, broken or without words leaves nothing in the
  History,** because the other app still has it. The page says why. If Android ends
  the app in the middle of decoding, that part is thrown away too: half a message
  would look like a whole one.
- **Without a history, the text of a shared file is there until its page is closed**
  and never written down. Nothing else would show it.
- The page of a shared file stays until someone closes it, so looking something up
  in the chat doesn't lose it. The next one takes its place.
- **Android decodes, Rust does the rest.** So Yappr brings no decoders of its own and
  plays what the phone plays. Mixing the channels and the change to 16 kHz can be
  tested without a phone.
- **Only what another app hands out is read,** never a path. A path could name a file
  of Yappr's own, such as the pairing.
- Several files at once can't be shared. Each has a page of its own, and only one
  can be shown.
- Passwords can't be spoken. What is said into a private tab isn't kept once it's
  typed.
- Nothing is backed up to Google, neither the history nor the pairing.
- `yappr://` links don't open the app. Someone could send one that pairs the phone
  with a computer of theirs. The picture is only read inside the app.
- The picture is read by Google's ML Kit, which comes inside the app and works
  offline. It would send Google how it's used, so what it sends with is taken out
  of the app. It isn't free software.
- The dots come from one place for all of them: `yappr-dots`, as WebAssembly in the
  app's screens. The phone shows as many columns around the cursor as fit.
- It's in English only, like the desktop app.

## Setup

- Someone who already paired a computer isn't asked for a code.
- Leaving the key for later skips trying it out.
- "Start when I log in" is on after setup. It can be turned off in Settings.
- Closing the window keeps your answers. The questions continue next time.
- "No sound yet" appears after 5 seconds of silence.

## Moving in from Handy

- Handy's folder is `com.pais.handy` in the data directory. Models are also in
  the Hugging Face cache, which other programs share, so only the repositories
  from the list are looked at. A portable Handy can be anywhere and isn't found.
- **A model counts by its size and checksum**, not by its name. All sizes in the
  list are accepted, not only the one Yappr would download, because Handy offered
  others in the past. If there are several, one is taken.
- Yappr has copies of its own. A link into Handy's folder would break as soon as
  Handy deletes the model, or the other way round.
- **Only values that say something are taken over.** An empty list of words, the
  usual microphone and Handy's usual threshold for words leave Yappr's settings
  alone. Words are added to the ones that are there.
- An import never turns the history on, only off. Handy without a history has a
  limit of 0.
- **A script isn't switched on.** Handy gives it the text as an argument, which
  every other program can read. Yappr would send it through the input, and the
  same script would get nothing.
- The way of inserting and the tool come along as they are. "Auto" says nothing,
  so a tool chosen in Yappr stays.
- Handy's key isn't used, since both apps would react to it.
- Handy's settings contain keys for AI services. They are skipped while reading,
  and the file's text is overwritten in memory afterwards.
- Stopping leaves the settings alone. Models that were complete by then stay.

## Updates

- The launcher is a small shell script. Updates never replace it, so a broken
  version can't stop it from going back.
- A new version counts as working once it runs, has looked at the hardware and
  survived 2 more seconds. It has 60 seconds for that.
- Before the trial, the history and settings are copied. Recordings aren't,
  because new versions don't change them.
- If a new version is undone, dictations from its few seconds of trial aren't in
  the history. Their text was inserted as usual.
- Starting Yappr during a trial waits until the trial is decided. Quitting
  during one puts it off to the next start.
- A version that didn't start isn't tried again by itself, only with "Retry".
- Building and signing a release happen on separate machines, so no library's
  build script gets near the private key.
- The previous version stays on disk. Older ones are deleted.
- `yappr update` is an extra command for computers without a screen.
- Releases are drafts at first, so that you can try them before anyone gets
  them.

## Looks

- **Dots are drawn as shapes, not as small boxes.** GPUI moves boxes to whole
  pixels, which made the dots uneven.
- Where the mockup and the written sizes differ, the mockup won: section titles
  are 17, the name next to the logo 24, page and dialog titles 26.
- The light green for "connected" is a little darker than in the mockup, to
  reach a contrast of 4.5 to 1.
- **Themes only change the window.** The pill lies over other apps and stays
  black, and the ghost keeps its colours. The phone only has light and dark, and
  follows its own setting.
- **There is no green theme.** Green means connected or switched on, amber is a
  warning and red a problem. They have to stand out in every theme, so none is
  built around one of them.
- **A theme this version doesn't know counts as "Same as the system".**
  Otherwise going back to an older version would lose all settings, not just the
  theme.
- Every theme has to pass the same tests: 4.5 to 1 for text, about 3 to 1 for the
  dots.
- Red on a red background is hard to read. So "Delete" gets a calmer background
  under the mouse, in menus as on buttons, and "Update failed" has no red one.
- Playing a recording uses `pw-play`, `paplay` or `aplay`, whichever is there.

## Known problems

- **GPUI stops if a keyboard reports a pressed key before its layout.** This
  only happened with a pretended keyboard on a screen that had no real one. The
  service starts Yappr again.
- Lines like "ICU4X data error" in the log come from a text library and mean
  nothing.
- A program that runs as you can read your history and pairing keys. The files
  are closed to other users, not to your own programs.
