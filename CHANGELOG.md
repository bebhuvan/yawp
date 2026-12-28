# Changelog

## 1.3.0 (2026-12-28)

- Linux: one portable x86-64 release archive now runs across Ubuntu 24.04 & 26.04 LTS, Linux Mint 22, Pop!_OS 24.04,
  Debian 13, Fedora, Arch and openSUSE — dropped the Pango 1.56 requirement (installing `AlbertSans.ttf` via Fontconfig),
  built on Ubuntu 24.04 (`glibc 2.39`) with an automated CI ABI ceiling gate (`scripts/check-abi`), and conditionally
  bundled a SHA-256-pinned `libgtk4-layer-shell.so.0` fallback only where the system lacks it.
- Linux: added automatic pasting on **Ubuntu / GNOME Wayland** and **KDE Plasma 6 Wayland** via the built-in XDG
  `RemoteDesktop` + `Clipboard` D-Bus portals (`gio::DBusConnection`, zero new crates, zero root daemon, rolling `0600`
  `restore_token`, zero idle wakeups) and on **X11** (Linux Mint Cinnamon, Xfce, MATE, i3, Ubuntu X11) via `xclip` +
  `xdotool`.
- Linux: added native **XDG `GlobalShortcuts`** portal support (GNOME 48+ / Ubuntu 26.04, KDE Plasma 6, Hyprland) for
  both **hold-to-talk** and **press-to-start, press-to-stop** shortcuts directly inside Preferences › Shortcut, with
  desktop-aware setup guides and automatic full `yawp-ctl` path resolution when `~/.local/bin` is not in `PATH`.
- Linux: "Start at login" now supports both `systemd --user` (where `graphical-session.target` is active) and XDG
  autostart (`~/.config/autostart/io.github.bebhuvan.Yawp.desktop` on Cinnamon, Xfce, MATE, and plain X11); avoided
  calling `gtk4-layer-shell` on X11 displays.
- Android: fixed delayed clipboard restoration in the floating mic (`YawpAccessibilityService`) so rapid back-to-back
  pastes preserve the user's original clipboard and a copied-only fallback is never overwritten; validated API keys
  against control characters and hardened custom model name/language checks.

## 1.2.2 (2026-12-27)

- Android: split microphone loudness out of `YawpUiState` so 31 Hz voice-meter updates no longer recompose app screens or
  wake the floating-mic accessibility collector while recording; removed redundant overlay layout passes.
- Linux: stopped the GTK4 voice-line frame-clock tick callback while the line is settled, eliminating continuous idle
  60–120 Hz wakeups whenever the window is open.
- Linux and Android: guarded streaming `getResult()` and `EarlyClean` checks so they only run when a streaming chunk
  actually decoded; skipped the throwaway 1.6 s silence wake-up stream for Nemotron Streaming.
- Linux and Android: precompiled and cached word-replacement rules and `SoundAlike` phonetic indices across dictations,
  switched Rust common-word lookup to binary search, anchored seam matching closest to the window midpoint for repeated
  words, decoded Linux offline retries ≤ 30 s whole-clip to match Android, and removed per-frame spool copies and
  redundant history/speed-log reads on Android.

## 1.2.1 (2026-12-26)

- Linux and Android: added **Nemotron Streaming** (`nemotron-3.5`, 40 languages including Hindi), a cache-aware streaming
  model that writes words live as you speak with near-instant stop and personal vocabulary support.
- Linux and Android: Nemotron Streaming defaults to your system or phone language (including Indian English → English) and
  adds a Language picker in Speech models that switches language in place without reloading the model.
- Linux and Android: fewer stray full stops and capitals in the middle of a sentence when pausing with offline models —
  joins ending in a full stop followed by a capital are now heard across too, after waiting 3 seconds for context.
- Linux and Android: hardened streaming spool recovery on disk-full or decode failures, prevented brief clicks from
  latching silent audio as speech, snapshotted the session language for English name matching, fixed Indic and Thai
  combining-mark trimming on Android, deduplicated floating-button accessibility tree walks, and updated About credits.

## 1.2.0 (2026-12-26)

- Linux and Android: a word in your vocabulary can say what it is misheard as, for example "Yawp", also heard as "EAP".
  yawp listens for the word, and writes it wherever it still hears the other. The words and replacements you have stay;
  a replacement that writes a word of your vocabulary is now shown with that word.
- Linux and Android: when you correct a name in a page right after saying it, yawp offers to remember it. It adds
  nothing unless you choose Remember.
- Linux and Android, with the two English models: a name from your vocabulary is written right when the model spelled it
  another way that sounds the same, such as "Zeroda" for "Zerodha", and "open code" becomes "OpenCode". Only a word the
  model wrote with a capital in the middle of a sentence is taken for a name, so "yawn" stays "yawn".
- Android: times follow the phone's 12 or 24-hour setting. They were always in 24 hours. Exported files keep them, so
  they read the same everywhere.
- Android: messages in a page show above the keyboard. They were hidden behind it.
- Speech models are easier to get. The list says how many words Fast and Accurate get wrong, a download shows how much
  has arrived and how long it still takes, and you can ask for several: they come one after another. When one is ready,
  one tap switches to it.
- A model download survives closing yawp or stopping it. What has arrived is kept, and Resume goes on from there.
- A phone or computer that loses power right after a model has arrived no longer ends up with one that will not open.
- Android: before the floating button is turned on, yawp says what it reads on your screen and asks you to agree. Until you
  do, it looks at nothing, even if it is switched on in Android's Accessibility settings. **If you use the button already,
  it is off after this update until you agree on Home.**
- Android: Home offers the floating button beside the keyboard, and says so if Android's own switch is still off. About
  links to the privacy policy.
- Android: yawp no longer calls itself an accessibility tool. A few apps hide sensitive fields from it now; use the yawp
  keyboard there. What you say with the floating button in a field that yawp cannot see is only copied, not kept.

## 1.1.1 (2026-12-25)

Fixes for the first day of 1.1.0. The Android app goes over 1.1.0 and keeps everything in it.

- Fewer stray capitals and full stops in the middle of a sentence, though not none. In a dictation longer than about 8
  seconds they came where yawp joins two parts; where a join looks wrong, it now listens across it. Some long
  dictations take a little longer to appear.
- Android: the first dictation into an empty WhatsApp message no longer starts with the word "Message". That was the
  box's grey hint, which WhatsApp reports as if it were text.
- Android: dictation is written into the reply box in X, and into fields of other apps built the same way, instead of
  only being copied. To find the field, yawp may look through the page around it; it keeps and sends nothing of it, and
  the [privacy page](https://bebhuvan.github.io/yawp/privacy.html) says so.
- Linux: when the microphone you chose gives no sound at all for 5 seconds, as earbuds do when their Bluetooth link
  breaks, yawp goes on with the system's default microphone and says so. It used to stay on "Wait for it".

## 1.1.0 (2026-12-25)

The Android app can now be downloaded, pages have folders and a journal, and Bluetooth earbuds work as the microphone on
Linux.

- Android: a ready-made app, `yawp-1.1.0-android-arm64.apk`, for Android 8 or newer on a 64-bit ARM phone. If you built
  yawp yourself, Android will not put this one over it: yours has to be uninstalled first, which **deletes its history,
  pages, journal and settings**. Export the history before that. The export leaves pages out, so copy the text of each
  page you want to keep into another app too.
- Parakeet Accurate and Parakeet Multilingual can be installed again. The files 1.0.0 downloads were replaced at their
  source on 24 December, and 1.0.0 is built to refuse files that changed. yawp now gets the tested files from
  addresses whose contents cannot change. Models you already have are not affected.
- A model download that is cut off goes on where it stopped, instead of starting again.
- Linux: the first dictation after a long break is no longer slow. The model stays in memory: about 1.1 GB for Accurate,
  0.3 GB for Fast.
- Parakeet Accurate could, rarely, lose a long passage spoken without a pause. yawp now notices and hears it again in
  parts.
- yawp asks before a shorter history deletes anything, and says how many dictations would go. It also asks before it
  deletes an unfinished recording.
- "Today" is right in a window or app left open past midnight.
- Linux: the list of dictations keeps your place when you star or delete one.
- Linux: messages show on top of Preferences.
- Linux: `~` works in the pages folder's address. If 1.0.0 put pages in a folder really called `~`, yawp points them out.
- Android: Home is as you left it when you come back, and Back closes a search.
- Android: shorter waits. yawp uses 3 processor threads instead of 4, and wakes a model that lay idle as you start to
  speak. If you had chosen another number of threads, please choose it again.
- Android: Undo stays for at least 7 seconds.
- Android: TalkBack says what is chosen in the settings.
- Linux: a click on a dictation copies it. It only worked from the keyboard.
- Android: something new on Home is in sight. It could be hidden just above the top of the list.
- Android: today's journal opens ready to type in, as on Linux.
- Undo after moving a dictation to a folder brings it back before the page is deleted, so it is never lost in between.
- Linux: words still being written when you leave a new, empty page go to a page of their own, not into the next one.
- Linux: Bluetooth earbuds can be chosen as the microphone. They were missing from the list, and choosing them by name
  recorded what they were playing.
- Linux: while it listens, yawp names the microphone it hears you through. It says "Wait for it", and holds the chirp,
  until the microphone gives sound: earbuds take a second or two.
- Linux: the line moves with quiet microphones too. Loudness is now measured in decibels, as on the phone.
- Linux: pages open in the main window and fill it, instead of a second window. A new page opens at once, called
  "Untitled", with no questions about a name or folder. Its title can be changed at any time, which renames the file.
- Linux: what you say into a page stays in the page. Home shows each page once, with its title and first line, and no
  longer repeats every passage.
- Linux: your dictation shortcut, used in a page's text, follows the page's rules and can be undone.
- Linux: the cursor stays in sight while you type at the bottom of a page, pages can be deleted (to the bin), and the
  page says when yawp is listening.
- Linux and Android: folders. Make, rename and delete them above the list of pages, start a page in one, and move
  pages between them from the list or the open page. A dictation on Home can be moved to a folder too, where it
  becomes a page (on Android, hold it and choose Folder).
  Folders are optional, one level deep, and real folders on your disk; deleting one keeps its pages.
- Linux and Android: the journal has a place of its own. "Journal" is always there above the list of pages, with a page
  for each day, the latest first and called by its date in words. Going back from today's entry shows the others.
- Linux and Android: looking at today's journal and leaving it no longer keeps an empty entry.
- Linux: opening a page puts the cursor in its text. It selected the title, so typing at once replaced the page's name.
- Linux: the Tab key reaches your dictations on Home.
- Android: the Undo message sits where it should on Home when only pages are left there.
- Android: a new page opens at once, with "Untitled" for a title you can fill in or change at any time. The questions
  about a folder and a name are gone, and a new page never opens an old one that has the same name.
- Android: what you say into a page stays in the page, and Home shows each page once. Search finds pages too.
- Android: in a page, the text and cursor stay above the keyboard while you type, a tap below the text goes on writing,
  and a page stays open while you look at its settings.
- Android: a page that another app or a sync changed while it was open is no longer written over; both are kept.
- Pages: words you speak go where the cursor is, or replace the text you selected. At the end of a page they are
  still a new paragraph.
- Pages: Undo takes back the last thing you said, and brings back what it replaced.
- Android: Revert after a Polish no longer throws away what you typed since. It goes away once you edit the page, as
  on Linux.

## 1.0.0 (2026-12-24)

A new app under the old name. yawp has been written again from nothing, as a native Linux app and an
Android app. It shares no code, settings or history with versions 0.2 and 0.3.

- Speech recognition on your own device with NVIDIA's Parakeet models, most of it done while you are still
  speaking.
- Linux: hold a key and speak into any window on Hyprland, Sway and similar desktops.
- Android: a voice keyboard, a floating button for any app, and quick notes. There is no ready-made Android
  download yet; `android/README.md` says how to build it.
- Your own vocabulary, word replacements and spoken commands.
- History you can search, star and export, and long-form pages kept as Markdown files.
- Optional clean-up of the text by an AI provider you choose, off by default.
- A line that writes loops as you speak: the louder you are, the bigger they get.
- A recording that fails, or is cut short by a crash, is kept so you can try it again.
