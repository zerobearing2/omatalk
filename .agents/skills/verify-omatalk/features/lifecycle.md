# Lifecycle

The Daemon loads the model at start and is ready when `model warm` appears. A press speaks within a fraction of a second. With the memory saver on (`unload_after_min` above 0), the Daemon unloads the model after that many idle minutes, its memory falls back to a floor, and the next press loads the model again first. The model runs one intra-op thread per physical core, none pinned to a cpu.

## Sub-features

- `start-warm` reaches `model warm` and `idle` after the Daemon starts.
- `first-audio` produces the first nonzero sample soon after a press, with the model loaded or unloaded.
- `unload-reload` unloads after the idle wait and loads again on the next press, logging `model unloaded` and `model loaded in N ms`.
- `memory-floor` keeps VmRSS after each unload under 100 MiB, and the floor does not creep across cycles.
- `unload-off` never unloads with `unload_after_min = 0`, the default.
- `unload-apply` applies a new `unload_after_min` at once: a wait already past unloads now, a new wait unloads with no speak, and 0 cancels a pending unload.
- `threads` runs as many intra-op threads as physical cores, each allowed on every cpu the process is.

## How to get to it (user POV)

- Log in, or run `systemctl --user restart omatalk.service`. The Daemon starts and loads the model.
- Press F8, or run `omatalk speak "text"`, and hear the first word.
- Turn on "Free memory when idle" in the bar panel, or run `omatalk config set unload_after_min 5`. It applies at once, with no press, and a Daemon restart keeps it. A hand edit of `config.toml` applies at the next press.

## Driving it with verify

Preconditions:

- `unload-reload` and `memory-floor` need a run whose Daemon unloads in seconds. Launch it with the minute seam: `RUN_ID=$(OMATALK_TEST_MINUTE_MS=1000 OMATALK_VERIFY_CONFIG_EXTRA='unload_after_min = 1' verify launch)`. One minute is then 1 s. Launch the other checks either way.
- `verify doctor "$RUN_ID"` exits 0.
- Hold `flock -x ~/.claude/orchestrate/memory-saver/perf.lock` around each drive below, never around `launch`.

- **Start to warm.** Run `verify drive-start "$RUN_ID" [MAX-MS]`. It stops the run's Daemon, starts it again, and times the `model warm` line. Pass: `result.txt` is `ok`, which needs `warm_ms` at most MAX-MS (default 5000) and `status idle` in `start.txt`. The new Daemon's log is the `log:` path `doctor` prints.
- **Press to first audio.** Run `verify drive-first-audio "$RUN_ID" [MAX-MS]`. It speaks one sentence and times the first nonzero sample the player receives. Pass: `first_audio_ms` in `first-audio.txt` is at most MAX-MS (default 1500). `model_before` says whether the press had to load the model, and `model-lines.txt` holds the `model loaded in N ms` line when it did. For an unloaded press on a seam run, wait past the 1 s minute. For a loaded one, run the drive twice back to back: a gap over 1 s unloads first (live: after a 2 s sleep both presses were `unloaded`, 735 to 749 ms; back to back the second was `loaded`, 321 ms).
- **Unload, reload, and floor.** On a seam run, run `verify drive-memory "$RUN_ID" [CYCLES]` (default 12). Each cycle waits for `model unloaded`, samples VmRSS, speaks, and samples VmRSS again once `model loaded in N ms` appears. `memory.tsv` has a row per cycle with the reload time. Pass: `result.txt` is `ok`, which needs the largest unloaded VmRSS of every cycle under 102400 kB, and the last within 10240 kB of the median of the second half of the cycles, all in `floor.txt`. With no unload in 30 s it fails and names the launch to use.
- **Unload off.** On a run launched without the seam, run `verify run "$RUN_ID" -- speak -- "Hello."`, wait 5 s, then `grep -c 'model unloaded'` on the `log:` path from `doctor`. The count is 0.
- **Apply a new wait at once.** On a seam run launched with no `unload_after_min` (a plain `OMATALK_TEST_MINUTE_MS=1000 verify launch`), run `verify drive-apply-unload "$RUN_ID"`. It sets 0, speaks, idles 3 s, and fails unless the model is still loaded (a precondition). Then three phases, each of which fails unless its speak loads the model. First, `config set unload_after_min 1` unloads the idle model in at most 1500 ms with no speak (`past_due_unload_ms`). Second, after a speak, `config set unload_after_min 5` unloads it by itself in at least 2000 ms and within 9 s (`armed_unload_ms`), with one new `model unloaded` line and `status` `idle` (`status_after`). Third, after a speak, `config set unload_after_min 2` followed by `config set unload_after_min 0` leaves no new `model unloaded` line 4 s later (`cancel_unloaded_lines 0`) and the model `loaded` (`model_after_cancel`). Pass: `result.txt` is `ok`. `apply.txt` holds the numbers and `model-lines.txt` the Daemon's `model` lines. It leaves `unload_after_min = 0`.
- **Threads.** Run `verify drive-threads "$RUN_ID"`. While the Daemon speaks, it lists every thread with its `Cpus_allowed_list` in `threads.txt`, and the intra-op threads in `intra.txt`. Pass: `intra_threads` in `summary.txt` equals `physical_cores`, and every intra-op thread allows the process's whole cpu list.

## Gotchas

- `OMATALK_TEST_MINUTE_MS` is read by the Daemon at start, and `verify launch` saves it for `drive-start`'s restart. Setting it on a later command changes nothing. Unset, `0`, or junk means a real 60 s minute.
- `config set` (and so the panel) tells the Daemon to re-read `config.toml`, and the new `unload_after_min` applies at once. A hand edit of the file does not tell it, so it applies at the next press. Setting 0 only cancels a pending unload: an already unloaded model stays unloaded until the next press.
- The first unload of a seam run comes 1 s after `model warm`, before any press. `drive-memory`'s cycle 0 is that floor. A fresh Daemon's floor then climbs for several cycles before it settles: one run measured 48, 72, 88 MB and then 89 to 90 MB, with later runs flat within 0.2 MB. That is why the creep check reads only the second half. Fewer than about 8 cycles on a fresh Daemon can fail it without a leak. A 40-cycle run (2026-12-12) went 47, 70, 86 MiB, then flat at 87 to 88 MiB (max 90260 kB). A 12-cycle run peaked at 90044 kB. These are seam-timing floors. The README's 53 to 85 MB comes from real one-minute waits, so do not compare them.
- Source gotchas: rest after 60 s shrinks memory independent of unload. A bad config at Daemon start disables the first unload. A failed reload reports an error, and the next press retries.
- `drive-first-audio` on a seam run is racy around the 1 s mark. Read `model_before` rather than assuming the state.
- ORT's pool threads take the name of the thread that loaded the model: `omatalk` after start, `omatalk-synth` after a reload. Count them as `drive-threads` does, not by name.
- Times include the CLI's own start and the harness's 10 ms poll. Compare numbers taken under `flock -x` on this machine only.
- A press while unloaded shows `speaking` during the load. `status` has no loading state.
