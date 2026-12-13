# Panel

The bar panel shows the Daemon's version and lets a user pick and preview a voice, set speed, media pause, wake lead, and the memory saver. Each control saves with `omatalk config set` when the user releases it, and reopening the panel shows what `config.toml` holds.

## Sub-features

- `panel-memory-toggle` turns the memory saver on at 5 min and off at 0, and shows the "Unload after" slider only while on.
- `panel-unload-slider` saves a whole number of minutes from 1 to 60.
- `panel-reopen` shows a value another client wrote after the panel closes and opens.
- `panel-speed` saves a speed rounded to 0.1.
- `panel-wake-lead` saves a wake lead rounded to 50 ms.
- `panel-pause-media` saves the media pause toggle.
- `panel-voice` saves the picked voice and speaks a preview in it.

## How to get to it (user POV)

- Click the omatalk glyph in the bar, or behind the tray chevron, to open the panel.
- Click the "Free memory when idle" toggle, drag a slider and release it, click "Pause media while speaking", or pick a voice from the dropdown.

## Driving it with verify

Preconditions:

- `verify doctor "$RUN_ID"` prints `status: idle`, and the run's config is the one `launch` wrote. Use a plain launch: the `initial` step expects `unload_after_min = 0`, so a seam launch with `OMATALK_VERIFY_CONFIG_EXTRA='unload_after_min = 1'` fails there.
- `quickshell` is installed and `$OMARCHY_PATH/shell` (default `/usr/share/omarchy/shell`) has `Commons` and `Ui`.

- **Every control.** Run `verify drive-panel "$RUN_ID"`. It opens the panel from `plugin/zerobearing.omatalk/Panel.qml` offscreen, wired to the run's binary, socket, and config, and runs the steps in `scripts/panel/shell.qml.in` in order. After each step it keeps `<step>.toml` and `<step>.png`, and `states.txt` has the panel's state line. Pass: `result.txt` is `ok`, which needs every line below and `real-config-mtime.txt` showing the same before and after.
  - `unload-on`: toggle on, controls shown, `5 min`, and `unload_after_min = 5` on disk.
  - `unload-30`: a release at 30.4 shows `30 min` and saves `unload_after_min = 30`.
  - `unload-off`: toggle off, controls hidden, and `unload_after_min = 0`.
  - `reopened`: after `config set unload_after_min 17` from outside and a close and open, the panel shows `17 min`.
  - `speed-1.7`, `wake-1250`: releases at 1.73 and 1233 save `speed = 1.7` and `wake_lead_ms = 1250`.
  - `voice-bella`: picking `af_bella` saves `voice = "af_bella"`, and the preview reaches the run's player as audio (`pcm.txt`).
  - `pause-on`: the toggle saves `pause_media = true`.
- **Look.** Read the PNGs in the drive directory. `unload-30.png` shows the "Unload after" slider at 30 min. `unload-off.png` hides it.

## Gotchas

- The version label is the CLI binary's `version`, not the running Daemon's.
- A saved unload value takes effect at the next press, because the Daemon re-reads the config per press. Live unload is `lifecycle.md`'s job.
- `drive-panel` does not drive the Preview button, error lines, the Off label, the daemon-down note, or the dropdown search with its English-only filter (`af_`, `am_`, `bf_`, `bm_`). `tst_panel.qml` covers them (`make test-plugin`).
- The harness swaps the panel's `KeyboardPanel` for `scripts/panel/CardStub.qml` and its `/usr/bin/omatalk` for the run's binary. If `Panel.qml` stops naming `/usr/bin/omatalk` as `launcherPath`, the drive refuses to start rather than run the installed binary.
- `drive-panel` restores the run's config when it ends, so later drives start from `af_heart` and `1.0`.
- The voice step speaks before `pause-on`, so the preview never pauses the user's media players. Keep that order when you add steps.
- The panel's status line and bar widget follow the Daemon through `BarWidget.qml`, which this drive does not load. Its QML tests are `make test-plugin`.
- `QT_QPA_PLATFORM=offscreen` prints a warning about `WAYLAND_DISPLAY`. It is expected. A warning that names `OmatalkPanel.qml`, `CardStub.qml`, or `shell.qml` fails the drive.
