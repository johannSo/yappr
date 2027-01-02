# To check by hand

What only a person at a real computer can check. Everything else is in the
automatic tests.

**One computer**

- [ ] `install.sh`, then start Yappr from the app menu. The icon is the ghost.
- [ ] Go through setup with your real microphone. The dots move when you speak.
- [ ] Add the shown lines to `bindings.lua`. Hold the key, speak, let go: the
      text appears.
- [ ] Tap the key very briefly, ten times. Nothing gets stuck.
- [ ] Shift and the key cancels.
- [ ] Under Shortcuts, choose "Any other keys" and press Super + Ctrl + Space.
      Use the new lines, and let go of the three keys in different orders. It
      stops every time, and Space still types a space afterwards.
- [ ] Dictate into a browser, a terminal and an editor, with umlauts and accents.
- [ ] Choose each way in Settings under "Put text into apps by" and dictate into
      a browser and a terminal. The clipboard is the old one afterwards.
- [ ] Turn on "Spoken symbols" and say "first new line second" into a chat, a
      browser and a terminal, once by typing and once by pasting. Nothing is sent or
      run, and the terminal has it on one line.
- [ ] Say your mail address with "at sign" and "dot", in English and in German.
- [ ] Choose digits, then words, and say a few sentences with numbers in them.
- [ ] Under "How text comes out", turn on everything and dictate twice in a row into
      a browser, a terminal and an editor. There is one space between the texts.
      Say "um" and "ähm" with your real model: they are gone.
- [ ] While you speak, the pill is visible and the app underneath keeps the
      keyboard.
- [ ] With a tray in the bar, the ghost is there. It turns into an ear while you
      speak, into a brain until the text is there, and back. Restart the bar: the
      icon comes back. A click on it opens the window.
- [ ] With a model that says "live text", speak a few long sentences. The words
      appear in the pill, the newest are always there, and you can go on typing and
      clicking below it. Only the finished text arrives, once.
- [ ] Do the same on a screen with another scale, with a second screen, and over a
      full-screen app.
- [ ] While live text is showing, press "Try again" on an older dictation. Its text
      comes at once, and the live text goes on.
- [ ] Turn on "Clean up what I say" and download its model. Speak a few sentences in
      English and German, with "um", repeated words and a correction. The text means
      what you said, and the History has both versions.
- [ ] The same on battery and while something else is busy. Is the wait still fine?
- [ ] Unplug a USB microphone while speaking. What you said before arrives.
- [ ] Restart the computer while speaking, and run `pkill -9 yappr` while speaking.
      Each time the recording is in the History afterwards, and "Try again" works.
- [ ] Suspend the computer while speaking and wake it up. Nothing gets stuck, and
      what you said before is there.
- [ ] Switch the theme on Omarchy. The window follows, the pill stays black.
- [ ] Choose another theme in Settings. The window changes at once, and the pill
      stays black. Switching light and dark on the desktop changes nothing now,
      until "Same as the system" is chosen again.
- [ ] Drag a voice message from WhatsApp out of the file manager onto the window.
      "Drop it here" covers the window, and the text is right. "Copy" works.
- [ ] The same with "Transcribe a file". The desktop's own window for choosing files
      opens. Close it without choosing: nothing happens.
- [ ] Dictate while a long file is on its way. The text comes about as fast as
      usual, and the file goes on afterwards.
- [ ] Copy the files in `examples/plugins` into `~/.config/yappr/plugins`. "Open the
      folder" in Settings → Plugins opens it, and both show up, switched off.
- [ ] Switch both on and dictate "um, this is a test". It comes without "um" and
      without a full stop. Speak German and English in turn as well.
- [ ] Add a script with `sleep 60` in it, switch it on and dictate. The text comes
      after 5 seconds, and the pill names the script, on GNOME a notification.
- [ ] Log out and in with "Start when I log in" on. The key works at once.
- [ ] With Handy and one of its models on the computer, let the setup bring them.
      The model works, the microphone is the same, and Handy still starts.

**GNOME**

- [ ] "Ask GNOME" in setup shows GNOME's question. Hold the key, speak, let go:
      the text appears.
- [ ] Dictate twice in a row into Text Editor, with umlauts and an emoji. The
      second text follows the first.
- [ ] The same in Firefox, in an Electron app and in a terminal.
- [ ] With "Spoken symbols" on, say "first new line second" into Text Editor and into
      a terminal. The terminal runs nothing and has it on one line.
- [ ] The first paste asks once, and not again after restarting Yappr.
- [ ] Say no to it. The text is on the clipboard and a notification says so.
- [ ] Choose Shift+Insert. It pastes in Text Editor and in a terminal.
- [ ] Before "Ask GNOME", choose another key to cancel. GNOME's question shows it,
      and it throws a recording away.
- [ ] Log out and in. The key works without a question.
- [ ] With Orca on, Tab through Settings. Every button says its name.

**Desktop with the GTX 1080**

- [ ] Yappr starts at all. This processor has no AVX.
- [ ] Settings → About → Help copies a report. It names the GTX 1080, not
      `llvmpipe`.
- [ ] Time the same recording with and without the graphics card:
      `time yappr transcribe test.wav`, and again with
      `VK_ICD_FILENAMES=/dev/null` in front.
- [ ] Fill the graphics memory with a game, then dictate. Text still comes.
- [ ] Suspend it right after letting go of the key, and wake it up. The text comes,
      or the recording is in the History. The next dictation works.

**Both together**

- [ ] Pair them over your real Wi-Fi and dictate on the laptop.
- [ ] How long from letting go to the text? Try a short and a long sentence.
- [ ] Close the laptop, wait a minute, open it and dictate straight away.
- [ ] Turn the desktop off and dictate, once with this laptop under "Transcribe on"
      and once without it.
- [ ] With a third computer: sort them with the mouse, and with Tab and Enter. Turn
      one after the other off and dictate. The pill says who does it. Turn them on
      again: the first one is used without a restart.
- [ ] Suspend the desktop in the middle of a sentence. The next one writes all of it.
- [ ] Stop Yappr on the desktop with `pkill -STOP yappr` and dictate, then go on with
      `pkill -CONT yappr`. The text arrives once.
- [ ] Turn Wi-Fi off in the middle of a sentence.
- [ ] Restart the desktop without logging in, with `loginctl enable-linger` on.
      The laptop connects.
- [ ] Dictate on both at the same time.

**With a phone**

- [ ] Scan the code from the screen, in every theme.
- [ ] Turn the computer's network off with the code on the screen. A hint takes its
      place, and the code is back with the network. Pair with it.
- [ ] On Android 17, say no to nearby devices. The app says what is missing.
- [ ] Speak on the phone and let the text appear on the computer: in a browser, a
      terminal and an editor, on Hyprland and on GNOME.
- [ ] Lock the computer and speak. Nothing is in the field for the password, and
      the text is on the phone's clipboard.
- [ ] Turn Wi-Fi off in the middle of a sentence. The recording is in the History.
- [ ] Turn on the bubble as the setup says. Speak into a chat, a browser and a
      search field, by tapping and by holding.
- [ ] The same with the keyboard. Go back to the usual one.
- [ ] Turn the bubble and the keyboard off in the app's Settings. The bubble is gone,
      and the usual keyboard is there. Turn both on again.
- [ ] Write a message with the keyboard, in English and in German: with slips, by
      gliding, with emoji. Fast, with both thumbs.
- [ ] Hold a letter in the first row: nothing of its accents is cut off. Hold enter,
      slide to each of the three and let go.
- [ ] Tap the globe and choose German, English and both. Type and speak with each.
- [ ] Write in both languages at once. Type a shortcut. Hold a suggestion and say
      never.
- [ ] Slide from delete over several words and back again.
- [ ] Type with one hand, on each side. Try the heights of the keys and the
      vibration.
- [ ] Log in somewhere with a password manager's suggestion above the keys.
- [ ] Turn on "Keep what I copy". Copy, pin and paste a text. A password copied from
      a password manager isn't in the list.
- [ ] Add a word on the phone and speak it. Delete it on the computer: it's gone from
      the phone.
- [ ] Tap into a word that was heard wrong and pick another one.
- [ ] Speak in the middle of a word and go on typing until the text comes.
- [ ] In a field for a password there are no suggestions and no letters above the
      finger, and nothing can be spoken.
- [ ] Tap twice quickly to stop: in the app, with the keyboard and with the bubble.
      The text arrives, and nothing new is recorded.
- [ ] Pair a second computer. Choose each and speak. Then turn the chosen one off:
      the text is on the phone's clipboard, and nothing is typed on the other.
- [ ] Sort them under "Transcribe on" in the app's Settings, and turn the first one
      off while you speak. The other one writes all of it.
- [ ] Keep another keyboard, set it up as "Your own keyboard" says, and speak through
      its microphone into a chat and a browser. The text is there once, and the
      keyboard is back. Cancel once, too. Try one from F-Droid and SwiftKey.
- [ ] The same with the computer off. The keyboard is back after the message, and the
      recording is in the History.
- [ ] On a Samsung phone and with Gboard, the page says that it isn't possible.
- [ ] Share a voice message from WhatsApp to Yappr, once with Yappr closed. Its text
      is there and can be copied, and nothing is typed on the computer. Go back.
- [ ] The same with the computer off. The recording is in the History, and "Try
      again" works once the computer is on.
- [ ] Share a song from the file manager, and one that is longer than 30 minutes.
- [ ] Take a call while it listens.
- [ ] Add the tile in the app's Settings, under "A tile for notes". Swipe down in a
      chat with the keyboard open, tap the tile, speak, and tap it again. The keyboard
      stays open, the notification shows that it listens, and the note is in the
      History. Nothing is typed in the chat or on the computer.
- [ ] Speak a note with the screen off for a minute. All of it is there.
- [ ] Lock the phone and tap the tile. It asks to unlock before it listens. Lock it
      while it listens: the tile stops it without.
- [ ] Get a call or play music while a note is recorded.
- [ ] Speak a note away from home. It waits in the History, and "Try again" works
      once you're back.
- [ ] Leave the phone alone for an hour, then speak straight away.

**Server in a container**

- [ ] On a home server, follow the README with Docker and `-p`, pair a laptop and a
      phone over your real Wi-Fi, and dictate with both. Scan the picture from
      `yappr pair --qr` in the terminal.
- [ ] The same with Podman without root, and once with `--network host`.
- [ ] Restart the server. Laptop and phone connect again by themselves.
- [ ] Remove the container and start a newer image with the same volume. Nobody has
      to pair again.
- [ ] With an AMD card and `/dev/dri`: the log says that the model is loaded on the
      Gpu, and a long recording is faster than without.
- [ ] The same with an NVIDIA card and the NVIDIA Container Toolkit.

**Coming from the old Yappr**

- [ ] Start the new one while the old one runs. It says so.
- [ ] Microphone and vocabulary have moved over.
- [ ] `~/.config/autostart/yappr.desktop` is gone and the service is on.
