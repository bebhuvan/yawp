# Contributing

Bug reports, measurements on your own voice or hardware, and fixes are all welcome.

**Reporting a bug.** Say which desktop (Hyprland, Sway, ...) or phone you use, the version, and what you
expected. On Linux, `journalctl --user -u yawp` helps; it holds timings, never your words.

**Before a change.** Read [DECISIONS.md](DECISIONS.md): it says why things are as they are and what was
already tried. If you disagree with one, open an issue first. [LEARNINGS.md](LEARNINGS.md) lists the
traps.

**Setting up.** The README has the build steps. Then:

```bash
mise install                              # the pinned checking tools
git config core.hooksPath .githooks       # refuses commits that contain secrets
```

**What a change needs**

- `scripts/verify` passes for the Linux app; for Android, `./gradlew testDebugUnitTest lintDebug` in
  `android/`. CI runs both.
- A bug fix comes with the test that would have caught it. Tests use no network and no microphone.
- A change meant to make yawp faster or more accurate comes with `scripts/bench` numbers from before and
  after, on the same quiet machine.
- A new dependency needs a reason in DECISIONS.md, an exact version, and a release at least 7 days old.
- Both apps follow the same rules for cutting, joining and tidying speech. Change one, and change the
  other or say why not.
- A speech model to offer needs its files in `assets.tsv`, pinned to addresses whose contents cannot change, one entry
  in `linux/src/models.rs`, and the same in `android/.../core/ModelCatalog.kt`. Tests compare the three. Say in
  DECISIONS.md how it did in `scripts/bench`.
- Never attach recordings or dictations with private words in them.

Contributions are accepted under the project's [MIT licence](LICENSE).
