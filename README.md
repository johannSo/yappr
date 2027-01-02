<div align="center">

<img src="assets/logo/icon-256.png" alt="The Yappr ghost, laughing" width="128" height="128">

# Yappr

Hold a key, speak, let go. What you said appears where your cursor is.

Speech is turned into text on your own computer, or on another one of yours.
No account, no cloud, no telemetry.

[What's planned](docs/todo.md)

</div>

![The Dictation page](docs/screenshots/dark/dictation.png)

Yappr is for Linux with Wayland, and made for Hyprland. Other compositors with
layer-shell and virtual-keyboard support, such as Sway, should work too. So does
[GNOME](#gnome), in its own way.

- [Install](#install)
- [First start](#first-start)
- [The key](#the-key)
- [GNOME](#gnome)
- [Getting text into apps](#getting-text-into-apps)
- [Choosing a model](#choosing-a-model)
- [Names and jargon](#names-and-jargon)
- [Cleaning up what you say](#cleaning-up-what-you-say)
- [Audio files](#audio-files)
- [Using a second computer](#using-a-second-computer)
- [Using your phone](#using-your-phone)
- [As a server in a container](#as-a-server-in-a-container)
- [Updates](#updates)
- [Coming from the old Yappr](#coming-from-the-old-yappr)
- [Coming from Handy](#coming-from-handy)
- [Commands](#commands)
- [Settings file](#settings-file)
- [Troubleshooting](#troubleshooting)
- [Building](#building)

## Install

You need a 64-bit x86 processor with SSE4.2, which is every one since about
2009, and PipeWire. A graphics card with Vulkan makes it faster but isn't
needed. Installing takes the same steps on every computer. There is no
separate server version. A home server can also run it
[in a container](#as-a-server-in-a-container).

Choose one of these. All files are in the
[releases](https://github.com/johannSo/yappr/releases).

**As a package.** It brings along everything Yappr needs. Download the one for
your system, then install it from the folder it's in:

| System | Command |
|---|---|
| Ubuntu 22.04 or newer | `sudo apt install ./yappr_*_amd64.deb` |
| Fedora 44 or newer | `sudo dnf install ./yappr-*.x86_64.rpm` |
| Arch | `sudo pacman -U yappr-*-x86_64.pkg.tar.zst` |

Yappr doesn't update itself then. For a new version, download its package and
install it the same way.

**As an AppImage,** a single file that runs without installing. It needs glibc
2.35, so Ubuntu 22.04 or something as new. Put `yappr-…-x86_64.AppImage` where it
can stay, then:

```bash
chmod +x yappr-*-x86_64.AppImage && ./yappr-*-x86_64.AppImage
```

Install `wl-clipboard` as well, and `wtype` unless you use GNOME or KDE. The
first start adds Yappr to your app menu and makes `~/.local/bin/yappr` a link to
the file, so that your key and "Start when I log in" find it. It doesn't update
itself. For a new version, quit Yappr, then start the new file once.

To remove it, turn off "Start when I log in", quit Yappr, and delete the AppImage
and these. Do that as well before you change to a package:

```bash
rm ~/.local/bin/yappr ~/.local/share/applications/yappr.desktop ~/.config/systemd/user/yappr.service
```

**From the archive,** which updates itself. It needs glibc 2.39, so Ubuntu 24.04
or something as new. Install what it needs first, on Arch with:

```bash
sudo pacman -S --needed wtype wl-clipboard vulkan-icd-loader alsa-lib libxkbcommon wayland
```

Download `yappr-…-x86_64-linux.tar.gz`, then:

```bash
tar xf yappr-*-x86_64-linux.tar.gz
```

```bash
./yappr-*/install.sh
```

Everything goes into your home directory, without root. The same folder has an
`uninstall.sh`. It keeps your history, settings and models. With `--everything`
it deletes those as well.

**As an Arch package of your own,** built from this repository:

```bash
git clone https://github.com/johannSo/yappr && cd yappr/packaging
```

```bash
makepkg -si
```

**An archive of your own.** With the packages from [Building](#building)
installed:

```bash
scripts/package.sh
```

```bash
dist/yappr-1.4.0/install.sh
```

For the graphics card, whichever way you choose, install its Vulkan driver as
well. On Arch that's `nvidia-utils`, `vulkan-intel` or `vulkan-radeon`. On Ubuntu
and Fedora, Intel and AMD work right away, and NVIDIA needs its own driver.

## First start

Open Yappr from your app menu, or run `yappr`. A few questions set it up: which
languages you speak, whether it's one computer or several, which microphone,
and which key. It then downloads a model that fits and lets you try it.

Closing the window leaves Yappr running. "Quit Yappr" is in Settings, and so is
"Start when I log in".

The window is light or dark, like your system. Under "Theme" in Settings you can
choose one of the two, or Cream, Rose, Ocean or Plum.

## The key

Wayland doesn't let apps listen for keys, so Hyprland has to run a command.
Yappr shows the lines for the key you chose, both during setup and in Settings
under Shortcuts. Any combination works, such as Super + Ctrl + Space: press it,
or type it if the desktop already uses it. Copy the lines into
`~/.config/hypr/bindings.lua`. Yappr never changes that file itself.

On Omarchy they look like this:

```lua
o.bind_hold("F8", "Start Yappr", "yappr start", "Stop Yappr", "yappr stop")
o.bind("SHIFT + F8", "Cancel Yappr", "yappr cancel")
```

And on plain Hyprland:

```lua
hl.bind("F8", hl.dsp.exec_cmd("yappr start"))
hl.bind("F8", hl.dsp.exec_cmd("yappr stop"),
  { release = true, transparent = true, ignore_mods = true, non_consuming = true })
hl.bind("SHIFT + F8", hl.dsp.exec_cmd("yappr cancel"))
```

For a combination like Super + Ctrl + Space the lines on plain Hyprland are
longer, so that it stops no matter which key you let go first. Take them from
the Shortcuts page.

If you'd rather press once to start and once to stop, bind `yappr toggle`.

While you speak, a small black pill at the bottom of the screen shows that
Yappr is listening. It never takes the keyboard. Anything shorter than 0.3
seconds is ignored, and a recording ends by itself after 5 minutes.

If your bar has a tray, Yappr's icon there turns into an ear while you speak and
into a brain until the text is there. A click on it opens the window. GNOME has no
tray of its own, so it needs an extension such as AppIndicator Support.

**Live text.** With a model that can write along, the pill also shows what you
have said so far. Words in grey may still change. It's only for looking at: when
you let go, Yappr transcribes the whole recording as always, and only that text
is inserted. The Models page says "live text" next to the models that can do it,
and searching for "live text" finds them. For German and other languages, take
Nemotron Streaming 3.5. If your computer is too slow for it, the words go away
and the dictation carries on. It works on the computer that does its own
transcribing, not with a second computer, on the phone or on GNOME, and you can
turn it off in Settings.

If something goes wrong on the way to the text, the recording is in your History
with "Try again". If Yappr or the computer is shut down while you speak, it's
there after the next start.

"Pause music and videos" in Settings does that while you speak. Whatever was
playing goes on as soon as the recording ends. It works with every player that
the media keys of a desktop can control, browsers included.

## GNOME

GNOME doesn't let apps press keys, listen for them or show something above other
windows. Yappr asks for what it needs instead, and never changes GNOME's
settings itself. You need `wl-clipboard`, but not `wtype`.

**The key.** With GNOME 48 or newer, click "Ask GNOME" during setup or in
Settings under Shortcuts. GNOME then asks you, and you can pick another key
there. The same question covers the key that cancels. Holding the key to talk
works. Older versions can't tell when a key is let go:
in GNOME's Settings, open Keyboard, then Custom Shortcuts, and add one that runs
`yappr toggle`.

**Text** goes straight into the text field that has the keyboard, through the
interface screen readers use. GNOME hides text fields until this is on:

```bash
gsettings set org.gnome.desktop.interface toolkit-accessibility true
```

Reopen your apps afterwards. In terminals, and in apps that can't be reached this
way, Yappr pastes. GNOME asks you once whether it may. If you say no, the text
waits on the clipboard. "Allow" in Settings asks again.

If you choose keys, a [tool](#getting-text-into-apps) or a script in Settings,
Yappr uses that instead of the text field. After pasting, the text stays on the
clipboard. There is no pill. GNOME shows
its own microphone sign while Yappr listens, and problems appear as
notifications.

## Getting text into apps

Yappr types the text. If an app doesn't get along with that, choose another way
in Settings under "Put text into apps by":

| | |
|---|---|
| Typing | Presses the keys, letter by letter |
| Pasting | Ctrl+Shift+V in terminals and Ctrl+V everywhere else |
| Pasting with Ctrl+V, Ctrl+Shift+V or Shift+Insert | Always these keys |
| My own script | Your script gets the text |
| Clipboard only | You paste it yourself |

After pasting, your old clipboard comes back. If something doesn't work, the
text is on the clipboard.

**The tool.** Small programs press the keys: `wtype`, `kwtype`, `dotool`,
`ydotool` or `xdotool`. "Automatic" picks one that is installed and works on
your desktop, which is `wtype` on Hyprland and Sway. Some have limits:

- `wtype` doesn't work on KDE and GNOME.
- `kwtype` only works on KDE, and types only if its version has `--stdin`.
- `dotool` needs your keyboard layout, such as `DOTOOL_XKB_LAYOUT=de`.
- `ydotool` needs `ydotoold` running and a US keyboard layout. Text with other
  characters than those is pasted.
- `xdotool` only reaches X11 apps.

**A script of your own.** It gets the text on its standard input, not as an
argument like in Handy, because every program on your computer can read
arguments. It has 30 seconds. If it ends with an error, the text goes to the
clipboard. This one adds everything you say to a file:

```bash
#!/bin/sh
text=$(cat)
printf '%s\n' "$text" >> ~/notes.txt
```

Make it executable with `chmod +x`, then write its path into Settings.

## Plugins

A plugin is a program or a script of your own that changes what you dictate
before it's inserted. It gets the text on its standard input and prints the
changed one:

```bash
#!/bin/sh
tr '[:lower:]' '[:upper:]'
```

Put it into `~/.config/yappr/plugins`, make it executable with `chmod +x`, and
switch it on in Settings → Plugins. With several on, you choose the order there.

**A plugin can read everything you dictate and do whatever you can do on this
computer.** Nobody checks it, so only switch on what you trust. New ones are
always off.

If one hangs, crashes or answers nonsense, your text goes on without it, and
Yappr says which one it was. The History also has the text as you said it.

They change what you dictate on this computer, and what you say into your phone
for this computer. What `yappr transcribe` prints and what this computer
transcribes for others stays as it is.

[docs/plugins.md](docs/plugins.md) explains how to write one, and
[examples/plugins](examples/plugins) has two to start with.

## Choosing a model

Setup and the Models page recommend one for your languages and your computer.
There are 78 to choose from. You can search them by name or language, and show
only the small or the most accurate ones. Yappr downloads them from Hugging
Face, checks them, and keeps them in `~/.local/share/yappr/models`.

The graphics card is used when it works. After installing a model, Yappr
measures once whether the card or the processor is faster and stays with that.

Every model has a grade from A to F for each of your languages, like in Handy.
An A makes very few mistakes, and an F gets much of it wrong. A dash means that
the model doesn't know the language, a question mark that nobody measured it.
With more than five languages there is one grade for all of them.

A few models may not be used for work. Yappr says so before it downloads one.

## Names and jargon

On the Vocabulary page, add the words Yappr should get right.

- **Words** are found even if they sound a little different: with "Hyprland" in
  the list, "hyperland" comes out right. A paired phone gets them too.
- **Replacements** change exactly what you enter, such as "k8" to "k8s". Use them
  for short words, and for whatever comes out wrong the same way every time.

## Cleaning up what you say

"Clean up what I say" in Settings takes out "um", repeated words and false starts,
and fixes grammar and punctuation, in English and German. It's off until you turn
it on, and needs a second model of 1.4 GB, which you download and delete right
there.

The model runs on your processor, on the computer you speak to. Nothing is sent
anywhere. It takes a second or two per sentence on a laptop, at most half a minute
for a long text, and about 1.6 GB of memory while you dictate. After ten minutes
without a dictation the memory is free again.

Yappr compares every sentence with what you said. If a number, a name, a "not" or
too many words differ, or the model is stuck, too slow or out of memory, you get
the sentence the way you said it. The History keeps both versions.

What a phone types on this computer is cleaned up as well. Text that stays on the
phone isn't, and neither is `yappr transcribe`. Texts under four words, other
languages and very long sentences stay as they are.

## Symbols and numbers

Both are in Settings under "Text", work in English and German, and are off at
first.

**Spoken symbols.** Say the name and get the symbol, with the spaces around it
that you would type:

| You say | You get |
|---|---|
| new line, new paragraph, *neue Zeile, neuer Absatz* | a line break, or an empty line |
| joni at sign example dot com, *joni At-Zeichen beispiel Punkt de* | joni@example.com, joni@beispiel.de |
| first underscore name, *Unterstrich* | first_name |
| yes slash no, backslash, hyphen, *Schrägstrich, Bindestrich* | yes/no, \\, - |
| open bracket … close bracket, *Klammer auf … Klammer zu* | ( … ) |
| open square bracket, open brace, open quote, *eckige Klammer auf …* | [ { " |
| question mark, exclamation mark, semicolon | ? ! ; |
| hashtag, ampersand, asterisk, plus sign, equals sign, percent sign | # & * + = % |

"dot" and "minus" only count in addresses and file names, as in "readme dot md".
Yappr leaves the words alone when they seem to be meant: "a new line of products"
stays. If a model keeps hearing "add sign", add a replacement to "at sign" on the
Vocabulary page. Replacements come first.

**Line breaks never press Enter,** because that would send your message in a chat
or run the line in a terminal. A text with a line break is pasted, even if you
chose "Typing". In a terminal you get a space instead, and also where Yappr can't
tell which app is in front, unless you choose "Pasting" or "Pasting with Ctrl+V".
That is the case on KDE and X11.

**Numbers.** Models write "3" or "three" as they like. Choose digits or words to
have it the same every time. Words are only used up to one hundred. Times, years,
versions, phone numbers and everything that isn't clear stay as they are: "one of
them", "half past two", "fünf vor zwölf".

The computer that writes the text decides. On a phone, that means text you send to
a computer, where it always arrives on one line. `yappr transcribe` prints what the model heard.

## How text comes out

In Settings, "How text comes out" has a few choices, with a preview that changes
along. Until you choose something, Yappr writes the text the way the model does.

| | |
|---|---|
| Capital letters | As heard, one at the start, or only small letters |
| Full stop at the end | As heard, always or never |
| Space after the text | So the next dictation doesn't stick to it |
| Leave out filler words | "I, um, think so" becomes "I think so" |

The list of filler words is yours to change, and can have phrases such as "you
know". Only whole words are left out. "Um" stays where it's German, as in "um acht
Uhr". If you say nothing but "hm", it stays too.

Addresses, paths and file names keep their capital letters. The computer that
writes the text decides, also for what a phone types there. `yappr transcribe`
prints what the model heard.

## Audio files

Drop a file onto the window, such as a voice message from WhatsApp, or click
"Transcribe a file" on the Dictation page. When it's done, "Copy" takes the text.
You can cancel, and dictate meanwhile: that always goes first.

WAV, MP3, M4A, AAC, FLAC and OGG work, the last with Opus or Vorbis inside, and
so does the sound of an MP4 video. A file can be two hours long at most. If another
computer does the work for this one, it does this too.

The text isn't typed anywhere and doesn't go into your History, because it's
usually what someone else said. It's gone when you close it. The file is only read.

In a terminal, and without a limit to the length:

```bash
yappr transcribe message.ogg
```

## Using a second computer

A quick desktop can do the work for a slow laptop. Install Yappr on both.

1. On the desktop, say during setup that one computer does the work for all of
   them, and that it's this one. Later, the same is "Let my other computers use
   this one" on the Computers page. It shows a code.
2. On the laptop, say that the other computer does the work, or use "Add a
   computer" on the Computers page. Paste the code there.

The code works once and for 10 minutes. The laptop remembers the desktop
afterwards and finds it again by itself after sleep or in another network.

The same in a terminal. On the desktop:

```bash
yappr serve
```

```bash
yappr pair
```

On the laptop, with the code from the desktop:

```bash
yappr pair yappr:…
```

**If one is off, the next one does it.** "Transcribe on" on the Computers page
lists who does the work, the first choice first. Move them with the arrows, for
example the desktop, then a mini PC, then this laptop. Each needs a model of its
own. If one is off, has no model, has too much to do or fails, the next one gets
the whole recording, and the pill says which one it is. The first choice is used
again as soon as it's back. "Don't use it" in the menu next to the arrows leaves
one out. If none of them can, the recording stays in your History with "Try
again".

**Sharing without logging in.** Yappr's service normally runs while you're
logged in. To let it start with the computer:

```bash
sudo loginctl enable-linger "$USER"
```

```bash
systemctl --user enable --now yappr.service
```

**Firewall.** The desktop has to accept connections on TCP port 7411. With
`ufw`:

```bash
sudo ufw allow from 192.168.0.0/16 to any port 7411 proto tcp
```

**Only for your home network or a VPN.** The connection is encrypted and only
paired computers get in, but don't forward this port on your router and don't
open it to the internet.

The desktop keeps the audio and text of other computers in memory while it
works on them. It never saves or logs them.

## Using your phone

With Yappr for Android you speak into the phone, and your computer turns it into
text. The text appears on the phone or at the cursor of the computer. It needs
Android 8 or newer and a computer with Yappr in the same network.

<img src="docs/screenshots/phone/dictation.png" alt="Speaking to the computer" width="240"> <img src="docs/screenshots/phone/bubble.png" alt="The bubble next to a text field" width="240"> <img src="docs/screenshots/phone/keyboard.png" alt="The keyboard" width="240">

1. Download `yappr-…-android.apk` from the
   [releases](https://github.com/johannSo/yappr/releases) on the phone and open
   it. Android asks whether you may install apps from there.
2. On the computer, open Computers and turn on the switch under "Sharing". It
   shows a code, also as a picture.
3. In the app, scan the picture or paste the code.

**On a computer.** On the app's Dictation page, choose the computer at the top,
then hold the button and speak. The text appears where the computer's cursor is,
the same way as your own dictations and with your vocabulary. The computer has to
allow that first: under Computers, turn on "Let … type here" for the phone. It's
off at first, because whoever has the phone could then type on your computer.
Nothing is typed while the screen is locked. The text is copied on the phone
instead. The cross above the button throws a recording away.

**With several computers**, such as one at your desk and one at the TV, pair each
of them: in the app's Settings, under "Your computers", tap "Add a computer". All
of them are then at the top of the Dictation page, and the text goes to the one
you choose there. Which of them turns your speech into text is another question:
"Transcribe on" in the app's Settings lists them, and if the first one can't, the
next one does it. That one never types for it: text for a computer that's off is
copied on the phone.

**In other apps on the phone** there are two ways, and the app helps you turn
them on:

- The bubble sits at the side of the screen next to every text field. Tap it to
  speak and again when you're done, or hold it. Hold it while it listens or writes
  to throw the recording away. You can drag it anywhere.
- The keyboard has letters like any other, and a microphone above them. Tap it to
  speak and again when you're done, or hold it. You can go on typing meanwhile.

Each has a switch in the app's Settings to turn it off. The keyboard also turns
back on there. For the bubble, Android asks you to allow it again.

**With your own keyboard.** You can keep the one you have and speak with Yappr
through its microphone button. Tap the check mark when you're done. The text is in
the field, and your keyboard is back. In the app, Settings, "Your own keyboard"
says what your keyboard needs and what is missing:

| Keyboard | How |
| --- | --- |
| HeliBoard, FlorisBoard, AnySoftKeyboard, Unexpected Keyboard, Fossify Keyboard, Thumb-Key, Fcitx 5 | Turn on Yappr Voice in Android's list of keyboards, and turn off Google Voice Typing if it's there |
| SwiftKey | Turn on "Answer other apps" in Yappr. In SwiftKey, turn off "Multi-modal voice typing" under "Rich input". Turn off Google Voice Typing in Android's list of keyboards |
| Gboard, Samsung Keyboard | Not possible. They only allow their own voice input. Use the bubble |

"Answer other apps" also works for other apps with a microphone button that ask
Android for speech. Yappr always shows that it listens and for which app. An app
that may not use the microphone itself can't start it: you tap once more. It gets
what you just said, never your History. In a field for a password, Yappr Voice
doesn't listen. SwiftKey doesn't tell which kind of field it is, so don't speak a
password there.

**A note from any app** goes into the phone's History and is never typed
anywhere. In the app's Settings, open "A tile for notes" and add the tile to
Quick Settings. Swipe down from the top in any app, tap the tile, speak, and tap it
again. A notification shows that Yappr listens and can also stop the note or throw
it away. Hold the tile to see your notes. While the phone is locked, it has to be
unlocked before the tile listens, but not to stop.

**The keyboard** knows English and German, also mixed. It suggests words and emoji,
corrects slips when you press space, and writes words you glide over the letters.
The next word can still correct the one before: "ill" becomes "I'll" once you write
"call". With both languages, the first few words tell it which one to suggest, and it
remembers the last one for each app.

- Delete straight after a correction brings back what you typed. Slide from
  delete to the left to remove whole words.
- Tap the globe to choose English, German or both, for typing and for speaking.
  Hold it for your other keyboards.
- Hold a key for accents and digits, and slide on the space bar to move the cursor.
- Hold enter for emoji, your other keyboard, typing with one hand and the settings.
- Hold a suggestion to never see it again.
- Was something heard wrong? Tap into the word, and those that sound like it are
  above the keys.
- Your password manager's suggestions are above the keys too, from Android 11 on.
- After copying something, a button to paste it is above the keys while there is
  nothing to suggest.

Under Settings, Keyboard there are also shortcuts, such as "mfg" for a whole
greeting, the height of the keys and how they vibrate. If you turn on "Keep what I
copy", the keyboard keeps it for an hour, or until you delete it if you pin it.

It learns your own words, which one you use next, and which language you write in
each app. That stays on the phone. It
never learns from passwords, addresses, private tabs or dictations. You can turn
that off, or let it forget everything.

**Your words** are names and others that you add yourself: under Settings, Keyboard,
or by holding a word you just typed. Only these are shared. Your computers spell
them right when you speak, and the phone knows those of your computers.

**A voice message**, such as one from WhatsApp: share it and choose Yappr. The app
shows its text, with a button to copy it. Nothing is typed anywhere. This works
with every recording that Android can play, up to 30 minutes long.

If no computer is on, the recording stays in the phone's History with "Try
again". Away from home it works through a VPN. The app doesn't update itself:
install the new APK over the old one.

## As a server in a container

For a home server or another computer without a screen. Yappr then only turns
speech into text for your other computers and phones. You need Docker or Podman
and a 64-bit x86 processor. With Podman, write `podman` instead of `docker`.

Start it with the name and the address this computer has in your home network:

```bash
docker run -d --name yappr --restart unless-stopped \
  --hostname "$(uname -n)" -e YAPPR_ADDRESS=192.168.1.20 \
  -p 7411:7411 -v yappr:/data \
  --read-only --cap-drop ALL --security-opt no-new-privileges \
  ghcr.io/vectrumcc/yappr
```

Download a [model](#choosing-a-model). The first one is used from then on:

```bash
docker exec yappr yappr models list --all
```

```bash
docker exec -t yappr yappr models install parakeet-tdt-0.6b-v3
```

Then get a code for each computer or phone. `--qr` also shows it as a picture
that the phone can scan:

```bash
docker exec yappr yappr pair --qr
```

Everything after that is the same as with [a second
computer](#using-a-second-computer) and [the phone](#using-your-phone). A paired
computer can also add and choose the server's models on its Models page.

**With a compose file.** Get
[compose.yaml](packaging/container/compose.yaml), write the address into a file
called `.env` next to it, and start it:

```bash
echo YAPPR_ADDRESS=192.168.1.20 > .env
```

```bash
docker compose up -d
```

The other computers then call it `home-server`. `YAPPR_NAME` in the same file
changes that.

**The address** goes into the code, because Yappr can't see from inside the
container how others reach it. Let your router always give this computer the same
one. Several are possible, with commas between them, such as one for your VPN. If
port 7411 is taken, use another one outside and say so:
`-p 8000:7411 -e YAPPR_ADDRESS=192.168.1.20:8000`. With `--network host` instead of
`-p`, Yappr finds its addresses by itself, and `YAPPR_ADDRESS` isn't needed.

**Only for your home network or a VPN.** TCP port 7411 has to be open there. The
connection is encrypted and only paired devices get in, but don't forward the port on
your router and don't open it to the internet. Docker opens it even if `ufw` says no.
On a server that is also reachable from the internet, publish it only at home, with
`-p 192.168.1.20:7411:7411`.

**Graphics card.** It works without one, and large models are faster with one. For a
card from AMD or Intel, add this:

```bash
--device /dev/dri --group-add "$(getent group render | cut -d: -f3)"
```

Podman without root needs `--group-add keep-groups` instead. NVIDIA needs its driver
and the [NVIDIA Container
Toolkit](https://docs.nvidia.com/datacenter/cloud-native/container-toolkit/latest/install-guide.html)
on the computer, and `--gpus all -e NVIDIA_DRIVER_CAPABILITIES=graphics`.

**Updating.** Yappr doesn't update itself in a container. Get the new image, remove
the container and start it again as above. Settings, paired devices and models are in
the volume `yappr`, so nobody has to pair again. Keep it to yourself: whoever has
it can pretend to be this computer.

```bash
docker pull ghcr.io/vectrumcc/yappr && docker stop yappr && docker rm yappr
```

With the compose file, `docker compose pull && docker compose up -d` does all of
that.

**When something is wrong,** `docker logs yappr` says what. It never contains what
someone said, or a code. `docker ps` shows whether the server is healthy, which
means that others can connect, and `docker exec yappr yappr status` says more.

## Updates

Yappr looks for a new version once a day and downloads it. "Update" in the
sidebar then updates your other computers first and this one last. If you
ignore it, each computer updates when you haven't dictated for half an hour. A
new version that doesn't start is undone, together with everything it changed.

A package or an AppImage doesn't update itself. Get the new one from the
[releases](https://github.com/johannSo/yappr/releases). Install the package over
the old one, or start the new AppImage once.

Only updates signed with this project's key are installed.
[docs/releasing.md](docs/releasing.md) explains how that works.

## Coming from the old Yappr

1. Quit the old one from its tray icon. If you don't, Yappr tells you that both
   are running.
2. Install this one and start it.

Your microphone, recording limit, way of inserting, light or dark theme and
vocabulary move over.
The old settings file stays as it is, with a copy beside it that ends in
`.before-1.0`. The new service replaces the old autostart entry. The keys you had
for `yappr --toggle` and `yappr --cancel` keep working.

Your old model files stay in `~/.local/share/yappr/models`. The new Yappr can't
use them, so you can delete those folders to save space.

The AI clean-up is a [switch](#cleaning-up-what-you-say) now, with another model.
Pausing from the tray icon, the Catppuccin and Tokyo Night themes, per-app styles,
the OpenClaw connection and inserting through `libei` are gone.
[docs/decisions.md](docs/decisions.md) has the full list.

## Coming from Handy

If Handy is on this computer, the first questions offer to bring your models and
settings along. Later, the same is in Settings under "Move in from Handy".

Yappr copies the models it knows and checks them, so you don't download them
again. On Btrfs and other file systems that can share data between files, the
copies take no extra space. Models in Handy's older formats don't work in Yappr.

Your languages, microphone, words, way of inserting and a few more settings come
along. Afterwards Yappr says what did and what didn't. Your key doesn't: as long
as Handy uses it, Yappr needs another one. Neither does a script, because Handy
gives it the text in another way. In Settings, a copy of the old settings
is kept beside the file. It ends in `.before-handy`.

Handy's own files are never changed, and it keeps working.

## Commands

```
yappr                    start, or show the window
yappr --background       start without a window
yappr start              start recording
yappr stop               stop and insert the text
yappr toggle             start or stop
yappr cancel             throw the recording away
yappr status             what Yappr is doing
  --shared               whether others can use this computer right now
yappr transcribe FILE    print what is said in an audio file
  --model ID             with this model
yappr models             the installed models
  list [--all]           the installed models, or every one there is
  install ID             download one
  remove ID              delete one
  use ID                 transcribe with this one
yappr serve              let your other computers use this one
  --foreground           and do nothing else, until it is stopped
yappr pair               print a code for another computer
  --qr                   and as a picture, for a phone
yappr pair CODE          use the computer this code comes from; with - instead
                         of the code, it is read from the input
yappr clients            the computers that may use this one
  list
  revoke NAME            stop letting one in
  typing NAME on|off     whether what is said there can be typed here
yappr update             install a new version that is ready
yappr quit               stop Yappr
```

## Settings file

`~/.config/yappr/settings.toml`. Quit Yappr before you edit it. These have no
switch in the window:

```toml
[dictation]
max_seconds = 300                  # a recording ends after this, at most 1800
unload_model_after_seconds = 600   # frees the memory when unused

[computers]
port = 7411                        # for other computers
```

| | |
|---|---|
| History, recordings, models, pairings | `~/.local/share/yappr` |
| Settings, plugins | `~/.config/yappr` |
| Log, when started by the service | `journalctl --user -u yappr` |

## Troubleshooting

`yappr status` says in a few lines what Yappr is doing and what is wrong.

**The key does nothing.** Run `yappr toggle` in a terminal. If that works,
Hyprland doesn't find the command. Write the full path into the binding, such
as `/home/you/.local/bin/yappr`.

**The pill says "Copied instead".** The text couldn't be typed, so it's on your
clipboard. Check that `wtype` is installed, or the
[tool](#getting-text-into-apps) you chose. With a script, check that it runs in a
terminal. On GNOME, see [there](#gnome).

**Characters go missing in one app.** Choose "Pasting" instead of "Typing" in
Settings, or another tool.

**It says that a plugin failed.** Your text is there, but without what the plugin
does. Settings → Plugins says what went wrong, and
[docs/plugins.md](docs/plugins.md) how to try it in a terminal.

**It hears nothing.** Choose another microphone in Settings. The dots there move
when it hears you.

**It's slow.** Check with `vulkaninfo --summary` that your graphics card shows
up. If it only lists `llvmpipe`, its Vulkan driver is missing. Without one,
choose a smaller model.

**The other computer doesn't answer.** On the desktop, `yappr status` has to say
that it's shared. Then check the firewall and that both are in the same
network. If the desktop was installed again, forget it on the laptop and pair
them anew.

**The phone doesn't find the computer.** Both have to be in the same network, and
the [firewall](#using-a-second-computer) has to let the phone in. On Android 17
or newer, Yappr also needs the permission for nearby devices.

**The switch for the bubble is grey.** Android does that with apps that aren't
from its store. Tap the switch once, then open the app info of Yappr, tap the
three dots and choose "Allow restricted settings".

**"Another program is in the way" when sharing.** Something else already uses
port 7411. `ss -tlnp | grep 7411` shows what it is. You can also choose another
`port` under `[computers]` in the settings file, before pairing.

**With the script or the AppImage, `yappr` isn't found.** Add `~/.local/bin` to
your `PATH`. On Ubuntu, logging in again is enough.

**The AppImage doesn't start and mentions FUSE.** Install `fuse3`.

## Building

On Arch:

```bash
sudo pacman -S --needed base-devel git rust clang cmake shaderc spirv-headers vulkan-headers vulkan-icd-loader alsa-lib fontconfig freetype2 libxkbcommon wayland
```

On Ubuntu 24.04, with Rust from [rustup.rs](https://rustup.rs):

```bash
sudo apt install build-essential cmake clang glslc spirv-headers libvulkan-dev libasound2-dev libfontconfig-dev libfreetype-dev libxkbcommon-dev libwayland-dev
```

```bash
cargo build --release --workspace
```

The speech engine is compiled from source, so the first time takes a while: 18
minutes on four cores.

To leave out Vulkan and everything it needs:

```bash
cargo build --release --workspace --no-default-features
```

The container image, with nothing but Docker or Podman installed:

```bash
docker build -f packaging/container/Dockerfile -t yappr .
```

The phone app is a project of its own, see [mobile/README.md](mobile/README.md).

The checks:

```bash
cargo fmt --check && cargo clippy --workspace --all-targets -- -D warnings && cargo test --workspace
```

Some tests use real models. The first time they download about 5 GB:

```bash
YAPPR_TEST_MODELS=~/yappr-test-models cargo test --workspace -- --ignored
```

[docs/manual-test.md](docs/manual-test.md) lists what only a person at a real
computer can check.

## Licence

MIT, see [LICENSE](LICENSE). Yappr follows in the footsteps of
[Handy](https://github.com/cjpais/Handy) and uses its engine,
[transcribe.cpp](https://github.com/handy-computer/transcribe.cpp), its recorder
and its list of models. Everything else inside is in
[THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md).
