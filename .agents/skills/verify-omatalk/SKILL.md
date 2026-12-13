---
name: verify-omatalk
description: >
  Prove a change to Omatalk on the real artifact: drive the CLI, the Daemon's
  lifecycle and memory saver, and the bar panel against an isolated Daemon,
  and route install changes to the VM harness. Use when validating a change
  to this repo, when the user says verify omatalk, or before claiming that
  speak, stop, status, render, config, the panel, or an install works.
---

# Verify Omatalk

Omatalk is a local CLI plus a Daemon on a Unix socket, and a bar plugin in `plugin/zerobearing.omatalk/`. `drive-panel` opens the plugin's panel in an offscreen Quickshell. Installs run in a VM, not on this machine (`features/installs.md`). The static site under `public/` is not part of a speech proof.

The harness is `.agents/skills/verify-omatalk/scripts/verify`. It builds `target/release/omatalk` when that binary is missing or older than `src/`, `data/`, `Cargo.toml`, or `Cargo.lock`, then starts a Daemon whose socket, config, and player are private to the run. It never uses the user socket at `${XDG_RUNTIME_DIR:-/run/user/$UID}/omatalk/omatalk.sock`, and it never runs `setup`.

Each run id names one directory, `/tmp/omatalk-verify/<run-id>/`. Instance state is `<run-id>/instance/`. Proof is `<run-id>/evidence/` and is not deleted by cleanup. Two runs need two ids. Do not share a directory.

`OMATALK_VERIFY_MODELS` overrides the model directory. The default is `~/.local/share/omatalk/models`, read only. The directory must contain `kokoro-v1.0.onnx` and `voices-v1.0.bin`. The Daemon also needs `libonnxruntime.so.1` and `libespeak-ng.so.1` on the loader path, or `ORT_DYLIB_PATH` for a different onnxruntime build.

The run's config sets `pause_media = false`, so a drive never pauses the user's media players.

The script unsets `OMATALK_TEST_FAKE_ENGINE`. That flag synthesizes silence and still returns `ok`. A proof that only checks `ok` does not show speech.

## Launch

From the repo root:

```sh
RUN_ID=$(.agents/skills/verify-omatalk/scripts/verify launch)
```

`OMATALK_VERIFY_CONFIG_EXTRA` is appended to the run's `config.toml` before the Daemon starts, and the Daemon reads `unload_after_min` at start. A later `config set unload_after_min` applies at once. With `OMATALK_VERIFY_CONFIG_EXTRA='unload_after_min = 1'` and `OMATALK_TEST_MINUTE_MS=1000` in the environment, a minute is 1 s, so the memory-saver unload and reload drives take seconds.

`launch` prints one line, the run id. It waits up to 90 seconds for a `model warm` line in the daemon log and `status` of `idle`. The Daemon prints `model warm` once the model is loaded and the socket is bound. There is no warm-up behind it.

`launch` exits non-zero if the binary, models, or libraries are missing, or if the Daemon does not reach `idle`. If the Daemon started and failed, `launch` runs cleanup itself.

## Doctor

Run this after launch, and again whenever a drive looks wrong, before the next drive.

```sh
.agents/skills/verify-omatalk/scripts/verify doctor "$RUN_ID"
```

Exit 0 means the recorded pid is alive, the socket is inside this run's instance directory, `omatalk version` matches `Cargo.toml`, the model files and libraries are present, the log contains `model warm`, and `status` is `idle` or `speaking`. Anything else exits 1 and is not worth driving. Do not point a command at the user Daemon to work around a failed doctor. On success it prints the paths later recipes use, including `log:`, the Daemon log.

## Drive

`run` executes one CLI invocation with the run's socket, config, and models, and appends the command, exit code, stdout, and stderr to `evidence/transcript.txt`.

```sh
.agents/skills/verify-omatalk/scripts/verify run "$RUN_ID" -- status
.agents/skills/verify-omatalk/scripts/verify run "$RUN_ID" -- config get
.agents/skills/verify-omatalk/scripts/verify run "$RUN_ID" -- speak -- "Hello from omatalk."
```

`drive-speak` is the speech proof. It records `status` across the utterance, requires stdout `ok`, requires a `speaking` sample and a later `idle` sample, and requires PCM with a nonzero sample.

```sh
.agents/skills/verify-omatalk/scripts/verify drive-speak "$RUN_ID" -- "Hello from the omatalk verification run. This second sentence keeps the utterance speaking long enough to observe."
```

`drive-stop` speaks, waits until `speaking`, sends `stop`, and requires a later `idle` plus stdout `ok`. A failure writes `result.txt` as `fail: speak failed`, `fail: stop exited N`, or `fail: stop stdout was not ok`, besides the never-`speaking` and not-`idle` failures.

```sh
.agents/skills/verify-omatalk/scripts/verify drive-stop "$RUN_ID"
```

`drive-render` is the file proof. It runs `render --out` twice with the real model, requires an audible 24 kHz mono 16-bit WAV and byte-identical output, and requires that the Daemon stayed `idle` and the player received nothing. It keeps `out.wav`. With no arguments it renders a two-paragraph script.

```sh
.agents/skills/verify-omatalk/scripts/verify drive-render "$RUN_ID"
.agents/skills/verify-omatalk/scripts/verify drive-render "$RUN_ID" -- --voice bm_george --speed 1.3 "Hello there, world."
```

`drive-panel` is the bar panel proof. See `features/panel.md`.

```sh
.agents/skills/verify-omatalk/scripts/verify drive-panel "$RUN_ID"
```

`drive-start`, `drive-first-audio`, `drive-memory`, `drive-apply-unload`, and `drive-threads` are the lifecycle and perf proofs. Each states a pass predicate and writes its numbers. See `features/lifecycle.md`.

Every drive prints the evidence directory it wrote under `evidence/drives/`, and `result.txt` there is `ok` only when its checks passed.

Speak with no text reads the selection file, then the clipboard file. `doctor` prints both paths. The command does not call `wl-paste`. The player is the harness `record-pcm` command, not `pw-cat`, so the machine's speakers stay quiet. The Daemon appends `--rate 24000 --channels 1 -` and writes raw s16le mono on stdin. `record-notify` appends the notification text instead of calling `notify-send`.

The feature map is `features/README.md`. A proof that uses one entry point is incomplete when that file lists others.

## Evidence

A speech proof has all of these.

- The CLI command, exit code, stdout, and stderr.
- A `status` sample of `speaking` and a later sample of `idle`. `speak` prints `ok` when the utterance starts, not when audio ends. `idle` from before the utterance does not count.
- A PCM file that is not all zeros. The harness config sets `sink_probe = ["false"]`, so the Daemon never adds the wake lead of silence, and the file is the utterance alone.
- The player argument line containing `--rate 24000 --channels 1 -`.

`drive-speak` writes that set under the directory it prints. `result.txt` in that directory is `ok` only when every check passed. Copy nothing by hand. The script writes the files.

Config and status proofs are the CLI transcript plus the on-disk config when the command writes it. Read `evidence/transcript.txt` and the config path from `doctor`.

Do not treat `OMATALK_TEST_FAKE_ENGINE` as a successful speech proof. The PCM check rejects its silence.

## Cleanup

```sh
.agents/skills/verify-omatalk/scripts/verify cleanup "$RUN_ID"
```

Cleanup sends `SIGTERM` to the Daemon pid `launch` recorded, then `SIGKILL` if that pid is still alive after five seconds. It does not search by process name. It copies the daemon log, the notify log, and any leftover PCM into `evidence/`, then deletes `instance/`. The evidence directory stays. Confirm the drive directory is still there after cleanup before calling the proof done.

A failed launch or a failed drive should be cleaned the same way before the next attempt.

## Helpers

The executable is `.agents/skills/verify-omatalk/scripts/verify`.

```sh
verify launch
verify doctor RUN
verify run RUN -- ARG...
verify drive-speak RUN [-- SPEAK-ARG...]
verify drive-stop RUN [-- SPEAK-ARG...]
verify drive-render RUN [-- RENDER-ARG...]
verify drive-panel RUN
verify drive-start RUN [MAX-MS]
verify drive-first-audio RUN [MAX-MS]
verify drive-memory RUN [CYCLES]
verify drive-apply-unload RUN
verify drive-threads RUN
verify await-status RUN WORD SECONDS
verify pcm RUN
verify cleanup RUN
```

`record-pcm`, `record-notify`, `capture-primary`, and `capture-clipboard` are the Daemon's configured commands. Do not invoke them as the user path.

## Shared host

This machine runs the user's own omatalk and Omarchy shell, and other agents may be measuring on it.

- Never touch the installed `omatalk.service`, the user socket, the running shell, `~/.config/omatalk`, or `~/.config/omarchy`. Every command that reads a config goes through a run, or sets `OMATALK_CONFIG` to a file inside one. `drive-panel` refuses to start otherwise, and it fails if the real `config.toml` changed.
- No `sudo`, and no `pkill -f` or `killall`. Stop only the pids a run recorded, with `cleanup`.
- Build under a shared lock and measure under an exclusive one, so a build never runs beside a timing: `flock -s ~/.claude/orchestrate/memory-saver/perf.lock cargo build --release --locked` before `launch`, so `launch` finds a fresh binary and does not build outside the lock, and `flock -x` on the same file around `drive-start`, `drive-first-audio`, `drive-memory`, and `drive-threads`.
- Never wrap `verify launch` in `flock`. The Daemon outlives the command, so a lock it inherited would stay held until cleanup. The harness closes inherited descriptors before it starts a Daemon, but keep `launch` outside the lock anyway.
