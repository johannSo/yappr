# Yappr for Android

Speak on the phone, and a paired computer with Yappr turns it into text. The
text appears on the phone or at the computer's cursor. It started as a copy of
the phone app from [Handy-Mobile](https://github.com/johannSo/Handy-Mobile)
0.13.1.

It's a Tauri 2 app of its own, outside the desktop's Cargo workspace, so building
Yappr for Linux never needs Android.

## Map

Everything is decided in `crates/yappr-phone`, which knows no Android: when to
connect, what is saved, where a text goes. Start there for anything about
behaviour. This folder only records, decodes, types and draws.

- `src/` are the screens, in React. `phone.ts` is their way to Rust, `android.ts`
  the one to Kotlin. `pages/` has a file per tab, `setup/` the first questions.
- `src-tauri/src/lib.rs` has the commands of the screens, `android.rs` what Kotlin
  calls.
- `dots/` makes WebAssembly from `crates/yappr-dots` for the screens.
- `src-tauri/gen/android/` is the Android project. Despite its name it's edited by
  hand. In `app/src/main/java/io/github/johannso/yappr/`:
  - `Phone.kt` is the way into Rust and hands out what happens.
  - `Dictation.kt` is one dictation, from the button to the text. The app, the
    keyboard, the bubble, the tile's notes and the voice input for others each have
    one.
  - `YapprKeyboardService.kt` is the keyboard. `KeysView.kt` has the keys and the
    fingers on them, `BarView.kt` what is above them, `EmojiView.kt` and
    `EmojiSearch.kt` the emoji, `ClipsView.kt` what was copied. `Autofill.kt` makes
    room for password managers, and `Feel.kt` knows the height and vibration.
    `Typing.kt` is their way into Rust, which decides what a key does and which
    words fit (`crates/yappr-phone/src/typing`).
  - `YapprBubbleService.kt` is the bubble next to a text field, an accessibility
    service. `Blob.kt` draws it and moves it.
  - `YapprTileService.kt` is the tile in Quick Settings, and `NoteService.kt`
    records its notes and shows the notification about it. `NoteActivity.kt` is on
    the screen unseen when a note begins, because Android demands it. What a tap
    does is in `crates/yappr-phone/src/tile.rs`.
  - `YapprVoiceService.kt` and `VoiceInputActivity.kt` are the two ways in which
    other keyboards get to Yappr: an input method that only listens, and an answer
    to `ACTION_RECOGNIZE_SPEECH`. Both show `VoiceView.kt` and share `Voice.kt`.
    Rust decides who may start it and what they're told
    (`crates/yappr-phone/src/voice.rs`).
  - `SharedFile.kt` decodes a recording that another app shares. What it has to
    sound like and what becomes of it is in `crates/yappr-phone/src/shared.rs`.
  - `MainActivity.kt` tells the screens which permissions are there and opens
    Android's settings. It also gets what other apps share.
  - `Theme.kt` is written by a test, as is `src/theme.css`. The colours are in
    `crates/yappr/src/ui/theme.rs`.

## Rules that are easy to break

- **The app ID `io.github.johannso.yappr` never changes.** Android would take it
  for another app. The Kotlin package and the names of the functions in
  `android.rs` contain it as well.
- **Nothing in `android.rs` may panic.** That would end the whole app.
- **Any app can open `VoiceInputActivity`.** It may only listen while it's in front,
  only for someone who gets the text, and at once only if they may use the
  microphone themselves. It never hands out anything but what was just said.
- Release builds are shrunk. What is only found by name needs a rule in
  `proguard-rules.pro`, or only the release breaks.
- **`NoteService` may only start while Android counts `NoteActivity` as on the
  screen.** Otherwise Android may refuse, or let it record silence. `speech.pcm`
  hides that, so check it without the file: `adb shell dumpsys audio | grep yappr`
  has to say `silenced:false`. Try it straight after unlocking too.
- The screens have their words in place, the keyboard, the bubble and the tile in
  `res/values/strings.xml`.

## The keyboard's words

`crates/yappr-phone/words` has a list for each language, which word follows which,
the emoji and their names. This writes them again:

```bash
../scripts/words.py
```

To see whether a change makes the keyboard better, let it type sentences it doesn't
know and compare the numbers:

```bash
../scripts/words.py --sentences /tmp/sentences
cargo run --release -p yappr-phone --example how_well -- /tmp/sentences
```

`FAST=1` only looks at what space does and is much quicker. `SHOW=1` prints what
came out wrong.

For another language, add its list there, its keys to `typing/layout.rs` and its
sounds to `typing/sounds.rs`.

## Building

You need Rust, [Bun](https://bun.sh), JDK 21 or 25 and the Android SDK with
platform 37 and an NDK.

```bash
rustup target add aarch64-linux-android armv7-linux-androideabi x86_64-linux-android wasm32-unknown-unknown
```

```bash
export ANDROID_HOME="$HOME/Android/Sdk" NDK_HOME="$HOME/Android/Sdk/ndk/<version>" JAVA_HOME=/usr/lib/jvm/java-21-openjdk
```

In this folder:

```bash
bun install
```

For the emulator:

```bash
bun run tauri android build --debug --target x86_64 --apk
```

For phones:

```bash
bun run tauri android build --target aarch64 --target armv7 --apk
```

The APK is in `src-tauri/gen/android/app/build/outputs/apk/`. A release build is
only signed if `src-tauri/gen/android/keystore.properties` names a key:

```properties
storeFile=/home/you/yappr-android.jks
password=…
keyAlias=yappr
```

Every update has to be signed with the same key, so keep it safe. It never
belongs in the repository.

## On the emulator

Turning on the keyboard and the bubble without going through the settings:

```bash
adb shell ime enable io.github.johannso.yappr/.YapprKeyboardService && adb shell ime set io.github.johannso.yappr/.YapprKeyboardService
```

```bash
adb shell settings put secure enabled_accessibility_services io.github.johannso.yappr/io.github.johannso.yappr.YapprBubbleService
```

Putting the tile into Quick Settings:

```bash
adb shell cmd statusbar add-tile io.github.johannso.yappr/.YapprTileService
```

Yappr Voice for another keyboard. Google's own is found first, so turn it off if the
image has it (`adb shell ime list -a -s` shows its name):

```bash
adb shell ime enable io.github.johannso.yappr/.YapprVoiceService
```

"Answer other apps" is turned on in the app. To try it, an app has to wait for the
result, as SwiftKey does. `adb shell am start` doesn't, so Yappr closes at once.

An emulator hears nothing. A debug build takes speech from a file instead, 16 kHz
with 16 bits and one channel, without a header:

```bash
tail -c +45 ../assets/speech/jfk.wav > /tmp/speech.pcm && adb push /tmp/speech.pcm /data/local/tmp/ && adb shell "run-as io.github.johannso.yappr sh -c 'mkdir -p files; cat /data/local/tmp/speech.pcm > files/speech.pcm'"
```

To share a voice message without another app, put one on the emulator and look up
its number:

```bash
ffmpeg -i ../assets/speech/jfk.wav -c:a libopus -b:a 16k /tmp/voice.ogg && adb push /tmp/voice.ogg /sdcard/Music/ && adb shell content call --uri content://media --method scan_volume --arg external_primary && adb shell content query --uri content://media/external/audio/media --projection _id:_display_name
```

```bash
FILE=content://media/external/audio/media/<number>; adb shell am start -a android.intent.action.SEND -t audio/ogg -d $FILE --eu android.intent.extra.STREAM $FILE --grant-read-uri-permission -n io.github.johannso.yappr/.MainActivity
```
