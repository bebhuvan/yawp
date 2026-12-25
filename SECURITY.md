# Security

## Reporting a problem

Please report anything that could expose someone's voice, words, keys or computer privately, through
[**Report a vulnerability**](https://github.com/bebhuvan/yawp/security/advisories/new) on GitHub, not
in a public issue. This is a small project maintained in spare time: expect a first answer within a
week. Only the latest release gets fixes.

## What yawp protects, and how

- **Your voice never leaves the device.** Speech is recognised locally. Audio is kept only for a
  dictation that failed, until you retry or delete it.
- **Your words leave only if you ask.** AI Polish and Auto-clean are off until you use them. They send
  text, and Auto-clean also sends your vocabulary, to the provider you chose. Plain HTTP is refused except
  to your own device.
- **Logs hold durations and sizes, never words.**
- **Downloads** are checked, file by file, against the SHA-256 in `assets.tsv` before they are unpacked or used.
  They come from GitHub and Hugging Face.
- **History, settings and kept audio** can be read only by your user account.

## What it does not protect against

- Your API key is stored as plain text in the settings file, readable only by you (on Android, only by
  yawp). On Linux you can keep it out of that file by naming an environment variable instead.
- Any program running as you can read yawp's files, as it can read your other files, and can control
  yawp through its socket.
- While pasting, the text is briefly on the clipboard, where a clipboard manager may record it.
- A model folder you add yourself is loaded as it is. Use ones you trust.
