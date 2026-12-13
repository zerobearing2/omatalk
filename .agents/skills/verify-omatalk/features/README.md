# Omatalk verification map

This directory is the maintained source for verifying the user-facing behavior of Omatalk. Read the index before driving the app, then use the matching feature file as the recipe.

The harness is `.agents/skills/verify-omatalk/scripts/verify`. Installs run in a VM through `tools/vm/run`. The site and the release path are not features of this map.

## Baseline preconditions

- Run `verify launch` and keep the printed run id.
- Run `verify doctor RUN` and require exit 0 and `status: idle` before the first drive.
- The isolated config starts at voice `af_heart`, speed `1.0`, and `pause_media = false`, plus any `OMATALK_VERIFY_CONFIG_EXTRA` from launch.
- The selection file and the clipboard file hold the sentences `doctor` prints. Speak with no text reads those files. It does not read the Wayland selection or clipboard.
- The player records PCM. It does not play through the speakers.
- Never drive a Daemon this run did not start. Never run `omatalk setup` or `omarchy pkg drop omatalk-bin`.

## Driving conventions

- Start every recipe from `status: idle` unless its preconditions say otherwise.
- Pass the run id from `launch` to every later command.
- Treat every command as literal. Keep quoted text and flags unchanged.
- Run CLI actions through `verify run` or the `drive-*` command named in the feature file.
- Follow the Shared host rules in `SKILL.md`: no sudo, no `pkill -f`, nothing under `~/.config/omatalk` or `~/.config/omarchy`, and `flock -x` around timing drives but never around `launch`.
- After a recipe changes voice or speed, set them back to `af_heart` and `1.0` before the next recipe.
- Do not delete `evidence/` during cleanup.

## Proof and skip reporting

- Capture the command and the resulting state, not only the final `ok`.
- Speech proof includes stdout `ok`, a `speaking` sample, a later `idle` sample, and a PCM file with a nonzero sample.
- CLI proof includes the command, stdout, stderr, and exit code in `evidence/transcript.txt`.
- A config change is proved by reading the config path `doctor` prints, not by the empty stdout of `config set`.
- Record the feature file and the entry point with every artifact. The drive commands do this by writing `evidence/drives/<stamp>/`.
- Report an unreachable path with the command that was run and the unmet precondition.
- Do not report a skipped entry point as verified through a different path.

## Feature entry contract

Each feature file starts with an H1 title and one paragraph describing the user-visible behavior. It then uses exactly four H2 sections in this order.

1. `Sub-features` lists short IDs with one line for each behavior.
2. `How to get to it (user POV)` lists every user entry point.
3. `Driving it with verify` starts with `Preconditions:` and uses labeled bullets that pair each user action with an exact command and observable result.
4. `Gotchas` lists traps that can waste or invalidate a verification run.

Keep implementation details out of the map. Name only user paths, stable handles, required state, commands, and observable proof.

## Features

- [Speak](./speak.md) covers text, a one-shot voice, the selection, the clipboard fallback, and an empty source.
- [Stop](./stop.md) covers cutting off an utterance that is already speaking.
- [Status](./status.md) covers idle, speaking, error, a Daemon that is not running, and the binary's version.
- [Render](./render.md) covers a script to a WAV file from arguments or stdin, its pauses, and its refusals.
- [Config](./config.md) covers reading and writing voice, speed, media pause, wake lead, and the memory saver wait, and listing voices.
- [Lifecycle](./lifecycle.md) covers start to `model warm`, press to first audio, unload and reload, the memory floor, and intra-op threads.
- [Panel](./panel.md) covers the bar panel's controls, offscreen, against the run's config.
- [Installs](./installs.md) covers the install scenarios in the VM harness.
