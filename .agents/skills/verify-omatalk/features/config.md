# Config

Config shows the saved voice, speed, media pause, wake lead, and memory saver wait, changes them, and lists the voices the model directory contains. The next utterance uses the file on disk. An utterance that has already started keeps the voice and speed it started with.

## Sub-features

- `config-get` prints all 12 keys, sorted, as `key = value` lines or one JSON line.
- `config-set-voice` saves a known voice.
- `config-set-speed` saves a speed from 0.5 through 2.0.
- `config-voices` lists the voice names.
- `config-set-pause-media` saves `true` or `false`.
- `config-set-wake-lead` saves a wake lead from 0 through 2000 ms.
- `config-set-unload-after` saves the memory saver wait from 0 through 60 minutes. 0 never unloads.
- `config-reject` refuses an unknown voice, a bad speed, wake lead, wait, or media pause, an unknown key, and a malformed file, and leaves the file unchanged.

## How to get to it (user POV)

- Run `omatalk config get`.
- Run `omatalk config get --json`.
- Run `omatalk config set voice af_bella`.
- Run `omatalk config set speed 1.25`.
- Run `omatalk config set pause_media false`, `omatalk config set wake_lead_ms 300`, or `omatalk config set unload_after_min 5`.
- Use the bar panel, which runs the same `config set` (see `panel.md`).
- Run `omatalk config voices`.
- Run `omatalk config voices --json`.

## Driving it with verify

Preconditions:

- `verify doctor "$RUN_ID"` prints `status: idle`.
- `config get` prints `voice = af_heart`, `speed = 1.0`, `pause_media = false`, `wake_lead_ms = 650`, and `unload_after_min = 0`. A run launched with `OMATALK_VERIFY_CONFIG_EXTRA` shows its extra keys instead. These commands need no Daemon, but use the run's config and models so the user file is not modified.

- **Read settings.** Run `verify run "$RUN_ID" -- config get`. Exit code is 0 and stdout holds the 12 keys sorted: `capture_clipboard`, `capture_primary`, `lang = en-us`, `media_bus`, `notify`, `pause_media`, `player`, `sink_probe`, `speed`, `unload_after_min`, `voice`, `wake_lead_ms`. It contains `voice = af_heart` and `speed = 1.0`.
- **Read settings as JSON.** Run `verify run "$RUN_ID" -- config get --json`. Exit code is 0 and the single stdout line is a JSON object whose `voice` is `af_heart`, `speed` is `1.0`, `pause_media` is `false`, `wake_lead_ms` is `650`, and `unload_after_min` is `0`.
- **Save a voice.** Run `verify run "$RUN_ID" -- config set voice af_bella`. Exit code is 0 and stdout is empty. The config file `doctor` prints now contains `voice = "af_bella"`. Set it back with `verify run "$RUN_ID" -- config set voice af_heart` and read the file again.
- **Save a speed.** Run `verify run "$RUN_ID" -- config set speed 1.25`. The config file contains `speed = 1.25`. Set it back with `verify run "$RUN_ID" -- config set speed 1.0`.
- **Save the other keys.** Run `verify run "$RUN_ID" -- config set wake_lead_ms 300`, `verify run "$RUN_ID" -- config set unload_after_min 5`, and `verify run "$RUN_ID" -- config set pause_media true`. Each exits 0 with empty stdout, and the file contains `wake_lead_ms = 300`, `unload_after_min = 5`, and `pause_media = true`. Set them back to `650`, `0`, and `false`.
- **List voices.** Run `verify run "$RUN_ID" -- config voices`. Exit code is 0, stdout is one name per line, and `af_heart` and `af_bella` are both present.
- **List voices as JSON.** Run `verify run "$RUN_ID" -- config voices --json`. Exit code is 0 and stdout is one line, a JSON array that holds `af_heart`. The panel reads this.
- **Reject a voice.** Run `verify run "$RUN_ID" -- config set voice not_a_real_voice`. Exit code is 1, stderr is `not_a_real_voice: not a known voice`, and the config file still has `voice = "af_heart"`.
- **Reject a speed.** Run `verify run "$RUN_ID" -- config set speed 2.1`. Exit code is 1, stderr is `2.1: speed must be between 0.5 and 2.0`, and the config file still has `speed = 1.0`. `fast` gives `fast: speed must be a number`.
- **Reject the other keys.** `config set unload_after_min 61`, `config set wake_lead_ms 99999`, and `config set pause_media maybe` each exit 1 with stderr `61: unload_after_min must be an integer between 0 and 60`, `99999: wake_lead_ms must be an integer between 0 and 2000`, and `maybe: pause_media must be true or false`. The file is unchanged. `config set unload_after_min -- -1` exits 1 with `-1: unload_after_min must be an integer between 0 and 60`. Without the `--`, clap exits 2 with `unexpected argument '-1'`.
- **Reject a key.** `config set bogus 1` exits 2 and stderr has `invalid value 'bogus' for '<KEY>'`. Bare `config` exits 2 with the help text.
- **Malformed file.** Back up the config file, add a duplicate `voice` line, and run `verify run "$RUN_ID" -- config get`. Exit code is 1 and stderr starts `config.toml:`. Restore the file.

## Gotchas

- `config set` prints nothing on success. The file is the proof.
- `config voices` reads the model directory. It does not need a running Daemon. A missing `voices-v1.0.bin` fails the command.
- Voice names look like `af_heart`. `not_a_real_voice` is rejected, and so is any name the voices file does not hold.
- Speed must be a number from 0.5 through 2.0. `fast` is rejected.
- `config set` writes the key even at its default, and keeps the file's other lines and comments.
- The Daemon reads `unload_after_min` at start and at each press. A new wait on an idle Daemon applies after the next press. See `lifecycle.md`.
- The harness sets `pause_media = false`. The real default is `true`. Setting it `true` and then speaking pauses the user's real media players over `busctl --user`. Set it back before any speech.
- These commands under `verify run` edit the run's config file. Running `omatalk config set` yourself, without the run's `OMATALK_CONFIG`, edits `~/.config/omatalk/config.toml`.
