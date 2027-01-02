# CLAUDE.md

Guidance for working on this repository. `README.md` is for users,
`docs/decisions.md` says why things are the way they are.

## What this is

Yappr: hold a key, speak, and the text appears at the cursor. Linux, Wayland,
Hyprland first. One Rust program is the app, the command line tool and the
server for paired computers. Speech recognition is `transcribe-cpp`, the window
is GPUI through `gpui-kit`.

## Answering

Short bullet points. The result first, then what changes the next step.

## Commands

```bash
cargo build --workspace                   # always the workspace, or features differ and C++ is rebuilt
cargo run -p yappr
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
YAPPR_TEST_MODELS=~/yappr-test-models cargo test --workspace -- --ignored  # real models, 5 GB
cargo test -p yappr --test updates        # one of: one_computer, two_computers, phone, plugins, serving, updates
scripts/package.sh                        # dist/yappr-<version>-x86_64-linux.tar.gz
scripts/packages.sh                       # .deb, .rpm, Arch and AppImage from that, needs nfpm
docker build -f packaging/container/Dockerfile -t yappr .  # the server's image
scripts/try-image.sh yappr 1.4.0          # starts it and checks what it promises
scripts/notices.py                        # after changing a dependency
scripts/words.py                          # word lists and emoji of the phone's keyboard
cargo run --release -p yappr-phone --example how_well -- /tmp/sentences  # how well it types, see mobile/README.md
```

The first build compiles the engine (18 minutes). Install `ccache` and set
`CMAKE_C_COMPILER_LAUNCHER` and `CMAKE_CXX_COMPILER_LAUNCHER` to it.

## Map

`crates/yappr-core`, everything without a window:

- `dictation.rs` is the state machine. It knows nothing of audio, models,
  network or windows. Start here for anything about behaviour.
- `app.rs` is the hub: one thread that owns all state and handles one `Event`
  after another. It publishes a `View` (`view.rs`) that the window draws.
  `app/updates.rs` is its part about updates, `app/order.rs` the one about which
  computer transcribes.
- `keeper.rs` keeps a dictation on disk while it's under way and is the one that
  writes the history (`history.rs`).
- `worker.rs` runs one transcription at a time and unloads idle models. It also
  replaces an engine that is stuck. `worker/live.rs` lets the engine write along
  while someone speaks, whenever nobody else needs it, with the words of `live.rs`.
  `engine/` wraps `transcribe-cpp`: silence, splitting, language detection.
- `clean_up.rs` is optional and has a language model take out fillers and fix the
  grammar. `clean_up/helper.rs` runs it in a process of its own (`process.rs`), on
  the speech engine's ggml (`qwen.cpp`). `check.rs` decides whether an answer may be
  used, start there. `app/clean_up.rs` is the hub's part, and where every finished
  text comes in: clean-up, then `output.rs`, then the plugins.
- `recorder.rs`, `insert.rs`, `player.rs`: microphone, cursor, speakers.
- `tray.rs` is the icon in the desktop's tray. Its pictures are in `assets/tray`.
- `audio_file.rs` reads audio files of every kind. `app/files.rs` is the hub's part.
- `desktop.rs` tells GNOME apart. `gnome/` is what only GNOME needs: `insert.rs`
  (the order of the ways, start here), `fields.rs` (AT-SPI), `portal.rs`,
  `keyboard.rs`, `shortcut.rs`, `notify.rs`. `pretended.rs` is a pretended GNOME
  on a private bus for tests. `app/gnome.rs` is the hub's part.
- `catalog.rs`, `recommend.rs`, `grading.rs`, `machine.rs`, `download.rs`: models.
- `handy.rs` moves in from Handy: it finds and checks models, `handy/settings.rs`
  translates settings, `app/handy.rs` is the hub's part. Handy's files are only
  read.
- `plugins.rs` sends a text through the user's own programs, on a thread of its
  own. `plugins/run.rs` runs one and stops everything it started. The hub's part
  is `app/plugins.rs`: every finished text goes through `write`, once, as the last
  step. `docs/plugins.md` is what plugins rely on.
- `net/`: `server.rs`, `identity.rs` (keys and who is paired) and `reach.rs` (which
  addresses others get, also from inside a container). The rest is in
  `yappr-link`: `protocol.rs` (messages), `code.rs` (pairing codes), `client.rs`.
- `update/`: `release.rs` (signature), `install.rs` (versions on disk),
  `run.rs` (order of an update). `packaging/launcher.sh` belongs to it.
- `settings.rs` also moves the old app's settings over. `vocab.rs` corrects
  words, `spoken.rs` writes spoken symbols and numbers, and `output.rs` is the last
  step before a text is written and has the order of all of them.
  `combination.rs` reads and names keys, `shortcuts.rs` makes the Hyprland lines.

`crates/yappr`, the program: `cli.rs`, `background.rs` (start and restart),
`serving.rs` (only sharing, as in the container, see `packaging/container`),
`session.rs` (finds the desktop), `fakes.rs` (what tests replace), and `ui/`
with a file per page. `ui/theme.rs` has every colour, `ui/parts.rs` the
building blocks.

`crates/yappr-link` is what both apps share: messages, codes, the client, files,
recordings, languages, and in `order.rs` who transcribes if the first one can't.
`crates/yappr-dots` has the dot displays.

`crates/yappr-phone` decides everything for the phone app and knows no Android.
Its `typing/` is the keyboard: `typist.rs` is what a key does (start there),
`guess.rs` and `glide.rs` find words, `tongue.rs` tells the language, `pairs.rs`
knows which word follows which, `sounds.rs` finds those that sound alike,
`learned.rs` remembers them. `taught.rs` shares added words with the computers.
`mobile/` is the app around it: Tauri with screens in React, a keyboard, a bubble
and a tile in Kotlin. A project of its own, see `mobile/README.md`. Its colours come
from `theme.rs`: `YAPPR_WRITE_THEME=1 cargo test -p yappr the_phone_has`.

## Rules that are easy to break

1. **Never lose what was said.** Every way a dictation can end leaves the text
   at the cursor, on the clipboard, or the recording in the history.
2. **Never insert twice.** Only the first answer to a dictation counts, and only
   the hub decides that.
3. **Never log or save what others say.** No transcripts or audio in logs. For
   paired computers, both stay in memory only.
4. **Nothing slow on the hub's or the window's thread.** Give it a thread and
   send an `Event` back.
5. **Nothing may need AVX.** No `-march=native`, no `target-cpu`. The engine's
   modules are chosen at runtime. `llvmpipe` never counts as a graphics card.
6. **Text goes to other programs through stdin**, never as an argument.
7. **Never change the user's Hyprland settings.** Only show lines.
8. **Nothing in the window beyond the mockup:** no error rates, ports, paths or
   hardware names. No colours outside `theme.rs`.
9. **Never redraw or recolour the ghost** in `assets/logo`.
10. **An update is only installed if it's signed.** `YAPPR_TEST_*` variables that
    weaken this exist only in debug builds. Changes to the database or settings
    have to survive going back; `install.rs` copies both before a trial.
11. **`packaging/launcher.sh` is never updated on installed computers.** It has to
    get along with every later version.
12. **The protocol gets old and new neighbours.** Add fields with
    `#[serde(default)]`. Raise the version only when one side can't cope.
13. **A phone types only if this computer lets it,** never into a locked screen, and
    the phone asks only once for each text.
14. `data/` is for training a model and isn't part of the app. Leave it alone.

## Testing without hardware

`fakes.rs` lists the variables: `YAPPR_TEST_MICROPHONE=file.wav`,
`YAPPR_TEST_OUTPUT=typed.txt`, `YAPPR_TEST_ENGINE="what it hears"` and more. The
tests in `crates/yappr/tests` start the real program with them, each copy with
folders of its own.

For screens, run a headless Sway with `WLR_BACKENDS=headless
WLR_RENDERER=pixman`, open a page with `YAPPR_TEST_PAGE` in a theme with
`YAPPR_TEST_THEME=light`, or any other name from `ThemeChoice`, and take
pictures with `grim`. `docs/screenshots` has the current ones.

## Style

- Plain words in comments, messages and commits. Comments say why.
- Tests are named like sentences.
- What the app says is short and friendly, and names the computer it means.
- Don't merge, tag or release. `docs/releasing.md` is for the owner.
