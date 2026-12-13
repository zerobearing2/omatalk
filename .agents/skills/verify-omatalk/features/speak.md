# Speak

Speak turns text into audio. The text comes from the command, or from the selection when the command has no text, or from the clipboard when the selection is empty.

## Sub-features

- `speak-text` speaks the words given on the command line.
- `speak-voice` speaks one utterance in another voice and leaves the saved voice unchanged.
- `speak-selection` speaks the selection when the command has no text.
- `speak-clipboard` speaks the clipboard when the selection is empty.
- `speak-empty` plays nothing and reports that there is nothing to read when both sources are empty.
- `speak-toggle` stops the utterance when the resolved text equals the playing text, or resolves to nothing. Blank inline text counts as none. Different text interrupts it with the new text, also from a no-text press that reads a different selection.

## How to get to it (user POV)

- Run `omatalk speak "text here"`.
- Run `omatalk speak --voice af_bella "text here"`.
- Press F8, which runs `omatalk speak` with no text.
- Run `omatalk speak` with no text in a terminal.

## Driving it with verify

Preconditions:

- `verify doctor "$RUN_ID"` prints `status: idle`.
- The saved voice is `af_heart`.
- The selection file contains `The selection says hello from omatalk.`
- The clipboard file contains `The clipboard says hello from omatalk.`

- **Speak text.** Run `verify drive-speak "$RUN_ID" -- "Hello from the omatalk verification run. This second sentence keeps the utterance speaking long enough to observe."` The command prints a drive directory. `result.txt` there is `ok`, `stdout.txt` is `ok`, `status.txt` contains `speaking` and a later `idle`, and `pcm.txt` lists a file marked `audio` whose args include `--rate 24000 --channels 1 -`.
- **One-shot voice.** Run `verify drive-speak "$RUN_ID" -- --voice af_bella "Hello from af_bella."` Then run `verify run "$RUN_ID" -- config get`. The drive directory's `result.txt` is `ok`, and `config get` still prints `voice = af_heart`. To prove the voice applied, compare this drive's `pcm/*.pcm` (not `*.args`) with a default-voice drive of the same text. They differ (310272 against 313344 bytes live).
- **Selection.** Run `verify drive-speak "$RUN_ID"`. The drive directory's `result.txt` is `ok`. The selection file is unchanged.
- **Clipboard fallback.** Empty the selection file, then run `verify drive-speak "$RUN_ID"`. Restore the selection sentence afterward. The drive directory's `result.txt` is `ok`, and the notify log does not contain `nothing to read`.
- **Unknown voice.** Run `verify run "$RUN_ID" -- speak --voice not_a_real_voice x`. Exit code is 1 and stderr is exactly `not_a_real_voice: not a known voice`.
- **Toggle.** Set `T="Hello from the omatalk verification run. This second sentence keeps the utterance speaking long enough to observe."`. Run `verify run "$RUN_ID" -- speak -- "$T"` and `verify await-status "$RUN_ID" speaking 15`. Run `verify run "$RUN_ID" -- speak -- "$T"` again, then `verify await-status "$RUN_ID" idle 3`. The second press stops the utterance.
- **Interrupt.** Start the same way. Run `verify run "$RUN_ID" -- speak -- "A different sentence."` Status stays `speaking`, and a new `*.pcm` appears in the `pcm:` directory. Wait for `idle` before the next drive.
- **Nothing to read.** Note the PCM directory listing. Empty both the selection file and the clipboard file, then run `verify run "$RUN_ID" -- speak`. Restore both sentences afterward. Exit code is 0, stdout is `ok`, `status` stays `idle`, the notify log gains a line `nothing to read`, and the PCM directory listing is unchanged.

## Gotchas

- `ok` means the Daemon accepted the command. It does not mean audio finished, and it does not mean any samples were produced.
- `status` becomes `speaking` when the utterance starts. That can be earlier than the first nonzero sample.
- Lines of `idle` recorded before `speaking` are the previous state. The proof needs `idle` after `speaking`.
- The harness sets `sink_probe = ["false"]`, so no wake lead of zeros precedes speech in the PCM file. With the real `pactl`, a suspended Bluetooth or HDMI default sink gets `wake_lead_ms` of zeros first.
- `drive-speak` clears this run's PCM directory before it starts. Copy the drive directory if you still need the previous utterance.
- `speak-empty` must use `verify run`, not `drive-speak`. `drive-speak` requires audio and will fail when there is nothing to read.
- A drive that repeats a sentence must wait for `idle` first, or the repeat stops the first (`speak-toggle`).
- A malformed `config.toml` makes `speak` print `ok` and notify `error: config.toml: ...` with no speech. That notice goes through the built-in `notify-send` (`src/daemon/mod.rs:154-160`), not the run's `record-notify`. It pops a real desktop notification and never reaches the run's notify log, so do not drive it on a shared desktop.
- An unknown voice fails in the CLI, so the Daemon is not contacted.
- With the Daemon down, `speak` prints `daemon not running` on stderr and exits 1 (source only).
- A player failure sets `status` to `error` and notifies `error: player exited`. Recipe in `status.md`.
