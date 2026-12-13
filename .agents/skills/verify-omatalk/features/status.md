# Status

Status tells a user whether the Daemon is idle, speaking, or in error, without changing the utterance. `version` prints the binary's version.

## Sub-features

- `status-idle` prints `idle` when nothing is playing.
- `status-speaking` prints `speaking` during an utterance.
- `status-error` prints `error` after a failed utterance.
- `status-down` prints an error when no Daemon is listening, and does not notify.
- `status-usage` refuses extra arguments with exit 2.
- `version` prints the binary's version without contacting the Daemon.

## How to get to it (user POV)

- Run `omatalk status`.
- Run `omatalk version`.

## Driving it with verify

Preconditions:

- `verify doctor "$RUN_ID"` prints `status: idle` for the idle check.
- The down check uses a socket path that does not exist inside the same instance directory. Do not use the user socket.
- The error recipe edits the run's config. Restore it before the next drive.

- **Idle.** Run `verify run "$RUN_ID" -- status`. Exit code is 0 and stdout is `idle`.
- **Speaking.** Run `verify drive-speak "$RUN_ID" -- "Hello from the omatalk verification run. This second sentence keeps the utterance speaking long enough to observe."` The drive directory's `status.txt` contains a `speaking` line. That line is this feature's proof.
- **Error.** Back up the `config:` file `doctor` prints. Set `player = ["false"]` in it, run `verify run "$RUN_ID" -- speak -- "x"`, and wait about 3 s. `status` prints `error`, the notify log gains `error: player exited`, and `doctor` exits 1. Run `verify run "$RUN_ID" -- stop`: `status` prints `idle`. Restore the config, and `doctor` exits 0 again. No relaunch is needed.
- **Daemon down.** `verify run` cannot do this, because it forces the run socket. Call the `binary:` path from `doctor` directly: `env OMATALK_SOCKET="$INSTANCE/missing.sock" OMATALK_CONFIG="$CONFIG" "$BINARY" status`. Take `INSTANCE` from the socket path by removing `/omatalk.sock`. Capture stdout, stderr, and the exit code by hand. Exit code is 1, stderr is `daemon not running`, and the live file at the `notify:` path is unchanged (`evidence/notify.log` exists only after cleanup).
- **Usage.** Run `verify run "$RUN_ID" -- status extra`. Exit code is 2.
- **Version.** Run `verify run "$RUN_ID" -- version`. Stdout is the version in `Cargo.toml` (`0.0.0-dev` on master). `doctor` checks the same value.

## Gotchas

- `status` does not send a notification when the Daemon is down. `speak` and `stop` do. A new notify line means the wrong command was run.
- `error` is a real Daemon state after a failed utterance. `doctor` rejects it until `stop` clears it.
- `await-status` can miss a short utterance if it starts after `speak` has already returned to idle. Use `drive-speak` for the speaking sample.
