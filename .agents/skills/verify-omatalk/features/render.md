# Render

Render writes a whole script to a WAV file with the real model. It does not use the Daemon, so nothing plays and `status` does not change.

## Sub-features

- `render-args` renders text given as arguments.
- `render-stdin` renders a script from stdin.
- `render-options` applies `--voice` and `--speed`.
- `render-daemon-down` works with no Daemon listening.
- `render-refusals` refuses a non-WAV path, empty text, empty stdin, an unknown voice, a bad speed, a missing `--out`, and no text with stdin on a terminal.

## How to get to it (user POV)

- Run `omatalk render --out PATH [--voice NAME] [--speed N] [TEXT...]`.
- Run `omatalk render --out PATH < script.txt`.

## Driving it with verify

Preconditions:

- `verify doctor "$RUN_ID"` prints `status: idle`.
- Write output under the run's `evidence/` directory. Never write over a file this run did not create.

- **Arguments.** Run `verify drive-render "$RUN_ID"`. `result.txt` in the printed directory is `ok`, `out.wav` is kept there, `wav.txt` gives its size, and `status.txt` holds `idle` samples and no `speaking` sample.
- **Options.** Run `verify drive-render "$RUN_ID" -- --voice bm_george --speed 1.3 "Hello there, world."` `result.txt` is `ok`. `wav.txt` `seconds` is whole seconds, so compare `bytes` against a default-speed drive of the same text: `--speed 1.3` gives 60460 against 78892 at 1.0 (`bm_george`).
- **Stdin.** Take `binary`, `models`, `config`, and `evidence` from `doctor`. Run `printf 'One. Two.\n\nThree.\n' | OMATALK_MODELS="$MODELS" OMATALK_CONFIG="$CONFIG" "$BINARY" render --out "$EVIDENCE/stdin.wav"`. Exit code is 0, stdout is `<path> N.N s`, and the audio is longer than `One. Two. Three.` on one line (2.6 s against 1.3 s).
- **Daemon down.** Run the same command with `OMATALK_SOCKET` set to `$INSTANCE/missing.sock`. Take `INSTANCE` from the socket path by removing `/omatalk.sock`. Exit code is 0 and the WAV is written.
- **Refusals.** Run `verify run "$RUN_ID" -- render --out x.mp3 hi`. Exit code is 1, stderr is `x.mp3: render writes .wav only; convert it with ffmpeg -i out.wav out.mp3`, and no file appears. Run `verify run "$RUN_ID" -- render --out x.wav "   "`. Exit code is 1, stderr is `nothing to read`, and no file appears. Run `verify run "$RUN_ID" -- render hi`. Exit code is 2 and stderr starts with `error:` and names `--out <PATH>`.
- **Refusals, voice and speed.** Each exits 1 with no file: `render --out x.wav --voice nope hi` gives `nope: not a known voice`, `--speed 9` gives `9: speed must be between 0.5 and 2.0`, and `--speed abc` gives `abc: speed must be a number`. `printf '' | OMATALK_MODELS="$MODELS" OMATALK_CONFIG="$CONFIG" "$BINARY" render --out "$EVIDENCE/empty.wav"` gives `nothing to read`.
- **Terminal stdin.** A pty is drivable: `script -qc "env OMATALK_MODELS=$MODELS OMATALK_CONFIG=$CONFIG $BINARY render --out x.wav" /dev/null </dev/null` prints `error: no TEXT given and stdin is a terminal`.

## Gotchas

- Render loads its own model, about 1 GiB, beside the Daemon. Each `drive-render` renders twice, so a long script takes twice as long.
- The default speed is 1.0, not the config speed. The default voice is the configured voice.
- A failed render leaves an existing target untouched. A success replaces it atomically.
- `--out` takes a path relative to the caller. The drive passes an absolute one.
- Pauses scale with 1/speed. A paragraph break is about 900 ms at speed 1.0 and a sentence joint about 550 ms. The stdin recipe shows it: 2.6 s against 1.3 s.
- `render --out x.wav` with no text and stdin on a terminal exits 2 with a usage error. Pipe the script in.
