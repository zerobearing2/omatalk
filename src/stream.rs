//! A Stream is one Utterance in flight: synthesis on the shared synth thread
//! feeding a playback thread that owns this Utterance's pw-cat processes.
//!
//! Ownership (no locks, no shared mutable state):
//! - the actor owns the `Stream` value; dropping it fires the `StopToken`.
//! - the synth thread owns the engine; it only sends PCM down a bounded
//!   channel and never talks to the actor.
//! - the playback thread owns the player process and is the single
//!   reporter of the Utterance's outcome: it notifies an error, then calls
//!   `report`.

use std::io::Write;
use std::os::fd::AsRawFd;
use std::panic::{self, AssertUnwindSafe};
use std::process::{Child, ChildStdin, Stdio};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::{Duration, Instant};

use crate::config::Config;
use crate::exec::{self, Argv};
use crate::sink::WakeProbe;
use crate::speech::{
    Delivery, Engine, LoadError, SAMPLE_RATE, SpeechError, StopToken, Text, Utterance, s16le,
};

/// How often the playback thread checks its token while waiting for PCM or
/// for pipe space. Bounds Interrupt latency; only ticks while speaking.
pub const TICK: Duration = Duration::from_millis(10);
/// Synth may run this many batches ahead of playback.
pub const PCM_QUEUE: usize = 4;
/// After SIGTERM + stdin close, how long a player gets before SIGKILL.
pub const REAP_GRACE: Duration = Duration::from_secs(1);
/// The panic hook in `daemon::serve` lets this thread's panics unwind into
/// the per-job `catch_unwind`; a panic anywhere else aborts the process.
pub const SYNTH_THREAD: &str = "omatalk-synth";
/// Quiet time after the last synthesis before the engine rests.
pub const REST_AFTER: Duration = Duration::from_secs(60);

#[derive(Debug, PartialEq)]
pub enum Outcome {
    /// All audio was written and the speech player exited after EOF.
    Finished,
    /// Text for the notify after `error: `: `player exited` or the engine's message.
    Failed(String),
    /// The token fired first. Never notified; the actor has moved on.
    Stopped,
}

/// Handle to the single synth thread. Cloneable sender; the thread exits when
/// every handle is gone.
#[derive(Clone)]
pub struct Synth {
    jobs: Sender<Job>,
}

/// Builds the engine again after an unload.
pub type Loader = Box<dyn Fn() -> Result<Box<dyn Engine>, LoadError> + Send>;

struct Job {
    utterance: Utterance,
    stop: StopToken,
    pcm: SyncSender<Pcm>,
    /// The press's setting: how long the model may idle after this job.
    unload_after: Option<Duration>,
}

enum Pcm {
    Samples(Vec<f32>),
    End,
    Failed(SpeechError),
}

/// What the synth thread holds, from freshest to freed.
enum Model {
    /// Synthesized recently.
    Hot(Box<dyn Engine>),
    /// Its arena is shrunk. Also the state at start, before any speech.
    Rested(Box<dyn Engine>),
    /// Dropped and trimmed. The next job calls the loader first.
    Unloaded,
}

/// A step the synth thread takes on its own when it has been quiet long enough.
#[derive(Clone, Copy)]
enum Step {
    Rest,
    Unload,
}

/// How long the synth thread has been quiet, and how long the last press
/// lets the model idle.
struct Quiet {
    since: Instant,
    unload_after: Option<Duration>,
}

impl Model {
    /// The next quiet step and when it is due, or `None` to wait for a job.
    /// An unload due no later than the rest skips the rest.
    fn next_step(&self, quiet: &Quiet, rest_after: Duration) -> Option<(Step, Instant)> {
        let unload = quiet
            .unload_after
            .map(|wait| (Step::Unload, quiet.since + wait));
        match self {
            Model::Hot(_) => {
                let rest = (Step::Rest, quiet.since + rest_after);
                Some(unload.filter(|&(_, at)| at <= rest.1).unwrap_or(rest))
            }
            Model::Rested(_) => unload,
            Model::Unloaded => None,
        }
    }

    fn advance(&mut self, step: Step) {
        *self = match (std::mem::replace(self, Model::Unloaded), step) {
            (Model::Hot(mut engine), Step::Rest) => {
                let _ = panic::catch_unwind(AssertUnwindSafe(|| engine.rest()));
                Model::Rested(engine)
            }
            (Model::Hot(engine) | Model::Rested(engine), Step::Unload) => {
                unload(engine);
                Model::Unloaded
            }
            (model, _) => model,
        };
    }

    /// The engine to run a job on, loading it first when unloaded. A failed
    /// load leaves `self` unloaded, so the next job tries again.
    fn checkout(&mut self, load: &Loader) -> Result<Box<dyn Engine>, SpeechError> {
        match std::mem::replace(self, Model::Unloaded) {
            Model::Hot(engine) | Model::Rested(engine) => Ok(engine),
            Model::Unloaded => reload(load),
        }
    }
}

/// Frees the engine's memory: glibc keeps most of what the model held
/// until `malloc_trim` hands it back.
fn unload(engine: Box<dyn Engine>) {
    let _ = panic::catch_unwind(AssertUnwindSafe(move || drop(engine)));
    // SAFETY: malloc_trim only returns free heap pages to the kernel.
    unsafe { libc::malloc_trim(0) };
    eprintln!("model unloaded");
}

/// Runs the loader. A load error or panic fails the press that needed the
/// model, because the synth thread has no one else to tell.
fn reload(load: &Loader) -> Result<Box<dyn Engine>, SpeechError> {
    let started = Instant::now();
    match panic::catch_unwind(AssertUnwindSafe(load)) {
        Ok(Ok(engine)) => {
            eprintln!("model loaded in {} ms", started.elapsed().as_millis());
            Ok(engine)
        }
        Ok(Err(e)) => Err(SpeechError(e.0)),
        Err(panic) => Err(SpeechError(format!(
            "internal error: {}",
            panic_message(&*panic)
        ))),
    }
}

impl Synth {
    /// Moves the engine onto its own thread. Jobs run one at a time in order;
    /// a job whose token already fired is skipped without touching the engine.
    /// When no job follows a synthesis within `rest_after`, the engine rests
    /// once. When none follows within the last job's `unload_after`, the
    /// engine is dropped and `load` builds it again for the next job.
    pub fn spawn(engine: Box<dyn Engine>, load: Loader, rest_after: Duration) -> Synth {
        let (jobs, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name(SYNTH_THREAD.into())
            .spawn(move || synth_loop(engine, load, rx, rest_after))
            .expect("spawn synth thread");
        Synth { jobs }
    }
}

fn synth_loop(engine: Box<dyn Engine>, load: Loader, jobs: Receiver<Job>, rest_after: Duration) {
    let mut model = Model::Rested(engine);
    let mut quiet = Quiet {
        since: Instant::now(),
        unload_after: None,
    };
    loop {
        let job = match model.next_step(&quiet, rest_after) {
            None => jobs.recv().ok(),
            Some((step, due)) => {
                match jobs.recv_timeout(due.saturating_duration_since(Instant::now())) {
                    Ok(job) => Some(job),
                    Err(RecvTimeoutError::Timeout) => {
                        model.advance(step);
                        continue;
                    }
                    Err(RecvTimeoutError::Disconnected) => None,
                }
            }
        };
        let Some(Job {
            utterance,
            stop,
            pcm,
            unload_after,
        }) = job
        else {
            return;
        };
        if stop.is_fired() {
            continue;
        }
        let result = model.checkout(&load).and_then(|mut engine| {
            let result = synthesize(&mut *engine, &utterance, &stop, &pcm);
            model = Model::Hot(engine);
            result
        });
        quiet = Quiet {
            since: Instant::now(),
            unload_after,
        };
        let _ = pcm.send(match result {
            Ok(()) => Pcm::End,
            Err(e) => Pcm::Failed(e),
        });
    }
}

/// Sends `utterance`'s audio down `pcm` until it ends, `stop` fires, or
/// playback is gone. The engine keeps no state across jobs that a panic
/// could corrupt, so odd input costs one Utterance, not the Daemon.
fn synthesize(
    engine: &mut dyn Engine,
    utterance: &Utterance,
    stop: &StopToken,
    pcm: &SyncSender<Pcm>,
) -> Result<(), SpeechError> {
    panic::catch_unwind(AssertUnwindSafe(|| {
        let mut audio = engine.speak(utterance, stop);
        while !stop.is_fired() {
            let Some(samples) = audio.next() else { break };
            // A closed channel means playback is gone (player died or stop).
            if pcm.send(Pcm::Samples(samples?)).is_err() {
                break;
            }
        }
        Ok(())
    }))
    .unwrap_or_else(|panic| {
        Err(SpeechError(format!(
            "internal error: {}",
            panic_message(&*panic)
        )))
    })
}

fn panic_message(panic: &(dyn std::any::Any + Send)) -> &str {
    panic
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| panic.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("panic")
}

/// One Utterance in flight. Not Clone: exactly one owner can stop it.
pub struct Stream {
    stop: StopToken,
}

impl Stream {
    /// Speaks `text` with the config snapshot taken at the press. Queues
    /// synthesis and starts the playback thread, which spawns the speech
    /// player and probes the sink in parallel with the first ORT run.
    /// `report` is called exactly once, from the playback thread, after any
    /// `error:` notify.
    pub fn start(
        text: Text,
        config: Config,
        synth: &Synth,
        report: impl FnOnce(Outcome) + Send + 'static,
    ) -> Stream {
        let Config {
            voice,
            speed,
            player,
            notify,
            sink_probe,
            wake_lead,
            unload_after,
            ..
        } = config;
        let wake = WakeProbe {
            probe: sink_probe,
            lead: wake_lead.get(),
        };
        let stop = StopToken::default();
        let (pcm_tx, pcm_rx) = std::sync::mpsc::sync_channel(PCM_QUEUE);
        let playback_stop = stop.clone();
        std::thread::Builder::new()
            .name("omatalk-play".into())
            .spawn(move || {
                let outcome = settle(
                    playback(&player, &wake, pcm_rx, &playback_stop),
                    playback_stop.is_fired(),
                );
                // Notify before the report, so the error is shown by the
                // time state flips to `error`.
                if let Outcome::Failed(msg) = &outcome {
                    eprintln!("error: {msg}");
                    exec::notify(&notify, &format!("error: {msg}"));
                }
                report(outcome);
            })
            .expect("spawn playback thread");
        let job = Job {
            utterance: Utterance {
                text,
                voice,
                speed,
                delivery: Delivery::Live,
            },
            stop: stop.clone(),
            pcm: pcm_tx,
            unload_after: unload_after.get(),
        };
        // The synth thread only exits with the process, so this cannot fail.
        let _ = synth.jobs.send(job);
        Stream { stop }
    }
}

impl Drop for Stream {
    /// Interrupt: aborts the in-flight ORT run and makes the playback thread
    /// cut the player (TERM, close stdin, grace, KILL) within one TICK.
    /// Never blocks the caller.
    fn drop(&mut self) {
        self.stop.fire();
    }
}

/// Stopped wins: an interrupted Utterance is never an error, even when the
/// player or engine failed after the token fired.
fn settle(outcome: Outcome, stopped: bool) -> Outcome {
    if stopped { Outcome::Stopped } else { outcome }
}

/// Playback thread body.
///
/// Invariant: on every exit path `pcm` is dropped BEFORE any player is cut.
/// A synth thread blocked on a full queue then unblocks at once instead of
/// waiting out REAP_GRACE, so the next Utterance's first ORT run is not delayed.
fn playback(player: &Argv, wake: &WakeProbe, pcm: Receiver<Pcm>, stop: &StopToken) -> Outcome {
    let Ok(mut speech) = Player::spawn(player) else {
        return PlayerExited.into();
    };
    // Synthesis runs meanwhile; the probe is bounded well under first PCM.
    let lead_frames = wake.measure().as_millis() as usize * SAMPLE_RATE as usize / 1000;
    let fed = speech
        .write(&s16le(&vec![0.0; lead_frames]), stop)
        .map_err(Outcome::from)
        .and_then(|()| feed(&mut speech, &pcm, stop));
    drop(pcm);
    match fed {
        Ok(()) => speech
            .finish(stop)
            .map_or_else(Outcome::from, |()| Outcome::Finished),
        Err(outcome) => {
            speech.cut();
            outcome
        }
    }
}

/// Writes PCM to `speech` as it arrives until synthesis ends (`Ok`), or the
/// player exits, synthesis fails, or the token fires.
fn feed(speech: &mut Player, pcm: &Receiver<Pcm>, stop: &StopToken) -> Result<(), Outcome> {
    loop {
        if stop.is_fired() {
            return Err(Outcome::Stopped);
        }
        match pcm.recv_timeout(TICK) {
            Ok(Pcm::Samples(samples)) => speech.write(&s16le(&samples), stop)?,
            // Disconnected: the job was skipped (token fired) or the synth
            // thread is gone; either way no more PCM is coming.
            Ok(Pcm::End) | Err(RecvTimeoutError::Disconnected) => return Ok(()),
            Ok(Pcm::Failed(e)) => return Err(Outcome::Failed(e.0)),
            Err(RecvTimeoutError::Timeout) => {
                if !running(&mut speech.child) {
                    return Err(PlayerExited.into());
                }
            }
        }
    }
}

/// One pw-cat (or compatible) process fed raw s16le mono at 24 kHz.
struct Player {
    child: Child,
    /// Non-blocking, so a full pipe never hides a stop.
    stdin: ChildStdin,
}

#[derive(Debug)]
struct PlayerExited;

impl From<PlayerExited> for Outcome {
    fn from(_: PlayerExited) -> Outcome {
        Outcome::Failed("player exited".into())
    }
}

impl Player {
    /// `argv + ["--rate", "24000", "--channels", "1", "-"]`, stdin piped and
    /// set O_NONBLOCK, stdout/stderr null.
    fn spawn(argv: &Argv) -> std::io::Result<Player> {
        let mut child = argv
            .command()
            .args(["--rate", &SAMPLE_RATE.to_string(), "--channels", "1", "-"])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()?;
        let stdin = child.stdin.take().expect("stdin is piped");
        let fd = stdin.as_raw_fd();
        // SAFETY: fd is a valid pipe fd owned by `stdin` for this whole call.
        unsafe {
            let flags = libc::fcntl(fd, libc::F_GETFL);
            libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
        }
        Ok(Player { child, stdin })
    }

    /// Writes all of `bytes`, polling for pipe space in TICK slices so a stop
    /// is seen within one TICK even when the player is not reading. Returns
    /// Ok early (writing nothing more) once the token fires.
    fn write(&mut self, mut bytes: &[u8], stop: &StopToken) -> Result<(), PlayerExited> {
        let stdin = &mut self.stdin;
        while !bytes.is_empty() {
            if stop.is_fired() {
                return Ok(());
            }
            match stdin.write(bytes) {
                Ok(0) => return Err(PlayerExited),
                Ok(n) => bytes = &bytes[n..],
                Err(e) if e.kind() == std::io::ErrorKind::WouldBlock => {
                    let mut fd = libc::pollfd {
                        fd: stdin.as_raw_fd(),
                        events: libc::POLLOUT,
                        revents: 0,
                    };
                    // SAFETY: one valid pollfd; a failed poll just loops.
                    unsafe { libc::poll(&mut fd, 1, TICK.as_millis() as libc::c_int) };
                }
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(_) => return Err(PlayerExited),
            }
        }
        Ok(())
    }

    /// Normal end: close stdin (EOF), wait for exit, polling the token each
    /// TICK (a stop during drain is cut). Non-zero exit is `PlayerExited`.
    fn finish(self, stop: &StopToken) -> Result<(), PlayerExited> {
        let Player { mut child, stdin } = self;
        drop(stdin);
        loop {
            match child.try_wait() {
                Ok(Some(status)) if status.success() => return Ok(()),
                Ok(Some(_)) | Err(_) => return Err(PlayerExited),
                Ok(None) if stop.is_fired() => {
                    terminate(&mut child);
                    reap(child);
                    return Ok(());
                }
                Ok(None) => std::thread::sleep(TICK),
            }
        }
    }

    /// Interrupt: SIGTERM first so pw-cat does not drain the pipe, then close
    /// stdin (pw-cat ignores TERM while stdin is open), then reap.
    fn cut(self) {
        let Player { mut child, stdin } = self;
        terminate(&mut child);
        drop(stdin);
        reap(child);
    }
}

fn running(child: &mut Child) -> bool {
    matches!(child.try_wait(), Ok(None))
}

/// SIGTERM, only while unreaped so the pid cannot have been reused.
fn terminate(child: &mut Child) {
    if running(child) {
        // SAFETY: kill has no memory preconditions; the pid is our unreaped child.
        unsafe { libc::kill(child.id() as libc::pid_t, libc::SIGTERM) };
    }
}

/// Waits up to REAP_GRACE for `child` to exit, then SIGKILLs it.
fn reap(mut child: Child) {
    let deadline = Instant::now() + REAP_GRACE;
    while Instant::now() < deadline {
        if !running(&mut child) {
            return;
        }
        std::thread::sleep(TICK);
    }
    let _ = child.kill();
    let _ = child.wait();
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{UnloadAfter, WakeLead};
    use crate::speech::Audio;
    use crate::testutil::{TempDir, log_lines, wait_for};
    use std::fs;
    use std::path::Path;
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::{Arc, Mutex};

    /// Yields fixed batches; can block before a batch until the test releases it.
    struct Scripted {
        batches: Vec<Vec<f32>>,
        /// Called with the batch index before it is yielded.
        before: Arc<dyn Fn(usize) + Send + Sync>,
    }

    impl Engine for Scripted {
        fn speak<'a>(&'a mut self, _: &'a Utterance, _: &'a StopToken) -> Audio<'a> {
            Box::new(self.batches.iter().enumerate().map(|(i, batch)| {
                (self.before)(i);
                Ok(batch.clone())
            }))
        }
    }

    struct Panics;

    impl Engine for Panics {
        fn speak<'a>(&'a mut self, _: &'a Utterance, _: &'a StopToken) -> Audio<'a> {
            panic!("odd input");
        }
    }

    fn text() -> Text {
        Text::new("Hello.").unwrap()
    }

    /// For a Synth whose model is never unloaded.
    fn never_loads() -> Loader {
        Box::new(|| Err(LoadError("unexpected load".into())))
    }

    fn argv(path: &Path) -> Argv {
        Argv::new(vec![path.display().to_string()]).unwrap()
    }

    /// A probe that fails, so no lead: the pre-lead behavior. The notify
    /// does nothing.
    fn config(player: &Path) -> Config {
        Config {
            player: argv(player),
            notify: Argv::new(vec!["true".into()]).unwrap(),
            sink_probe: Argv::new(vec!["false".into()]).unwrap(),
            wake_lead: WakeLead::parse("600").unwrap(),
            ..Config::defaults()
        }
    }

    /// A pactl that reports `sink` as the default sink, in `state`.
    fn probe(dir: &TempDir, sink: &str, state: &str) -> Argv {
        argv(&dir.script(
            "pactl",
            &format!(
                "#!/bin/sh\ncase \"$*\" in\n  get-default-sink) echo {sink} ;;\n  'list sinks short') printf '98\\t{sink}\\tPipeWire\\ts16le 2ch 48000Hz\\t{state}\\n' ;;\n  *) exit 1 ;;\nesac\n"
            ),
        ))
    }

    /// Starts one Stream; the receiver yields its single outcome.
    fn start(
        engine: impl Engine + 'static,
        player: &Path,
    ) -> (Stream, std::sync::mpsc::Receiver<Outcome>) {
        start_with(engine, config(player))
    }

    fn start_with(
        engine: impl Engine + 'static,
        config: Config,
    ) -> (Stream, std::sync::mpsc::Receiver<Outcome>) {
        let synth = Synth::spawn(Box::new(engine), never_loads(), REST_AFTER);
        let (tx, rx) = std::sync::mpsc::channel();
        let stream = Stream::start(text(), config, &synth, move |outcome| {
            tx.send(outcome).unwrap();
        });
        (stream, rx)
    }

    /// Starts one Stream whose notify appends to a log; the receiver yields
    /// the outcome with that log as it stood when `report` ran.
    fn start_notified(
        engine: impl Engine + 'static,
        player: &Path,
        dir: &TempDir,
    ) -> (Stream, std::sync::mpsc::Receiver<(Outcome, String)>) {
        let log = dir.path().join("notify.log");
        let notify = argv(&dir.script(
            "notify",
            &format!("#!/bin/sh\nprintf '%s\\n' \"$1\" >> {}\n", log.display()),
        ));
        let synth = Synth::spawn(Box::new(engine), never_loads(), REST_AFTER);
        let (tx, rx) = std::sync::mpsc::channel();
        let config = Config {
            notify,
            ..config(player)
        };
        let stream = Stream::start(text(), config, &synth, move |outcome| {
            let notified = fs::read_to_string(&log).unwrap_or_default();
            tx.send((outcome, notified)).unwrap();
        });
        (stream, rx)
    }

    fn batches(batches: Vec<Vec<f32>>) -> Scripted {
        Scripted {
            batches,
            before: Arc::new(|_| {}),
        }
    }

    /// Blocks before batch `at` until the returned sender is dropped.
    fn gated(batches: Vec<Vec<f32>>, at: usize) -> (Scripted, std::sync::mpsc::Sender<()>) {
        let (release, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let before = Arc::new(move |i: usize| {
            if i == at {
                let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
            }
        });
        (Scripted { batches, before }, release)
    }

    /// Yields `first`, then holds.
    fn then_hold(first: Vec<f32>) -> (Scripted, std::sync::mpsc::Sender<()>) {
        gated(vec![first, vec![0.0; 24]], 1)
    }

    fn outcome(rx: &std::sync::mpsc::Receiver<Outcome>) -> Outcome {
        rx.recv_timeout(Duration::from_secs(10))
            .expect("stream ended")
    }

    /// A player that records its argv and everything it reads, per pid.
    fn echo_player(dir: &TempDir) -> std::path::PathBuf {
        let d = dir.path().display();
        dir.script(
            "echo-player",
            &format!(
                "#!/bin/sh\nprintf '%s\\n' \"$*\" >> {d}/args.log\ncat >> {d}/captured.$$.bin\n"
            ),
        )
    }

    fn captured(dir: &TempDir) -> Vec<Vec<u8>> {
        fs::read_dir(dir.path())
            .unwrap()
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| {
                p.file_name()
                    .unwrap()
                    .to_string_lossy()
                    .starts_with("captured.")
            })
            .map(|p| fs::read(p).unwrap())
            .collect()
    }

    #[test]
    fn feeds_s16le_on_stdin_with_rate_and_channel_args() {
        let dir = TempDir::new("feed");
        let first = vec![0.5, -0.5, 0.25, -0.25];
        let second = vec![1.5, -1.5];
        let (_stream, rx) = start(
            batches(vec![first.clone(), second.clone()]),
            &echo_player(&dir),
        );
        assert_eq!(outcome(&rx), Outcome::Finished);

        let want = [s16le(&first), s16le(&second)].concat();
        assert_eq!(
            want,
            [
                0xff, 0x3f, 0x01, 0xc0, 0xff, 0x1f, 0x01, 0xe0, 0xff, 0x7f, 0x01, 0x80
            ]
        );
        assert_eq!(
            captured(&dir),
            [want],
            "one player got every batch in order"
        );
        let args = fs::read_to_string(dir.path().join("args.log")).unwrap();
        assert_eq!(args, "--rate 24000 --channels 1 -\n");
    }

    #[test]
    fn lead_of_silence_precedes_speech_only_on_a_suspended_bluetooth_or_hdmi_sink() {
        const BT: &str = "bluez_output.F4_2B_7D_4B_D0_63.1";
        const HDMI: &str = "alsa_output.pci-0000_c1_00.1.hdmi-stereo-extra2";
        const ANALOG: &str = "alsa_output.pci-0000_c1_00.6.analog-stereo";
        let samples = vec![0.5, -0.5];
        for (sink, state, lead_ms, want_lead_bytes) in [
            (BT, "SUSPENDED", 600, 28_800),
            (HDMI, "SUSPENDED", 600, 28_800),
            (BT, "SUSPENDED", 250, 12_000),
            (BT, "RUNNING", 600, 0),
            (BT, "IDLE", 600, 0),
            (HDMI, "RUNNING", 600, 0),
            (ANALOG, "SUSPENDED", 600, 0),
            (BT, "SUSPENDED", 0, 0),
        ] {
            let dir = TempDir::new("lead");
            let config = Config {
                sink_probe: probe(&dir, sink, state),
                wake_lead: WakeLead::parse(&lead_ms.to_string()).unwrap(),
                ..config(&echo_player(&dir))
            };
            let (_stream, rx) = start_with(batches(vec![samples.clone()]), config);
            assert_eq!(outcome(&rx), Outcome::Finished);
            let want = [vec![0; want_lead_bytes], s16le(&samples)].concat();
            assert_eq!(
                captured(&dir),
                [want],
                "{sink} {state} {lead_ms} ms: want {want_lead_bytes} bytes of lead"
            );
        }
    }

    #[test]
    fn failing_missing_or_hung_probe_is_no_lead_and_no_delay() {
        let dir = TempDir::new("bad-probe");
        let hung = dir.script("hung", "#!/bin/sh\nexec sleep 10\n");
        let samples = vec![0.5, -0.5];
        for probe in [
            argv(&dir.script("fails", "#!/bin/sh\nexit 1\n")),
            argv(&dir.path().join("no-such-pactl")),
            argv(&hung),
        ] {
            let run = TempDir::new("bad-probe-run");
            let started = Instant::now();
            let config = Config {
                sink_probe: probe.clone(),
                ..config(&echo_player(&run))
            };
            let (_stream, rx) = start_with(batches(vec![samples.clone()]), config);
            wait_for("speech bytes", Duration::from_secs(5), || {
                captured(&run).contains(&s16le(&samples)).then_some(())
            });
            let took = started.elapsed();
            assert!(
                took < crate::sink::PROBE_TIMEOUT + Duration::from_millis(300),
                "{probe:?} delayed first PCM by {took:?}"
            );
            assert_eq!(outcome(&rx), Outcome::Finished);
        }
    }

    #[test]
    fn stop_during_the_lead_sends_term_within_a_tick() {
        let dir = TempDir::new("stop-lead");
        let log = dir.path().join("log");
        let player = dir.script(
            "not-reading",
            &format!(
                "#!/bin/sh\ntrap 'echo killed >> {l}; kill $!; exit 0' TERM\necho start >> {l}\nsleep 100 &\nwait\n",
                l = log.display()
            ),
        );
        // Two seconds of lead is more than a pipe holds, so playback is
        // parked in the lead write when stopped.
        let config = Config {
            sink_probe: probe(&dir, "bluez_output.X.1", "SUSPENDED"),
            wake_lead: WakeLead::parse("2000").unwrap(),
            ..config(&player)
        };
        let (engine, _release) = gated(vec![vec![0.1; 24]], 0);
        let (stream, rx) = start_with(engine, config);
        wait_for("players started", Duration::from_secs(5), || {
            (!log_lines(&log, "start").is_empty()).then_some(())
        });
        std::thread::sleep(Duration::from_millis(200));

        let stopped_at = Instant::now();
        drop(stream);
        wait_for("killed", Duration::from_secs(1), || {
            (!log_lines(&log, "killed").is_empty()).then_some(())
        });
        let latency = stopped_at.elapsed();
        assert!(latency < Duration::from_millis(50), "stop took {latency:?}");
        assert_eq!(outcome(&rx), Outcome::Stopped);
    }

    #[test]
    fn synth_runs_ahead_of_a_player_that_is_not_reading() {
        let dir = TempDir::new("slow");
        let d = dir.path().display();
        let player = dir.script(
            "slow-player",
            &format!("#!/bin/sh\nsleep 1\ncat >> {d}/captured.$$.bin\n"),
        );
        let yielded = Arc::new(Mutex::new(Vec::new()));
        let seen = yielded.clone();
        let started = Instant::now();
        let engine = Scripted {
            batches: vec![vec![0.1; 200_000]; 3],
            before: Arc::new(move |_| seen.lock().unwrap().push(started.elapsed())),
        };
        let (_stream, rx) = start(engine, &player);
        wait_for("three batches synthesized", Duration::from_secs(5), || {
            (yielded.lock().unwrap().len() == 3).then_some(())
        });
        assert!(
            started.elapsed() < Duration::from_millis(500),
            "synth must not wait on the pipe"
        );
        assert_eq!(outcome(&rx), Outcome::Finished);
        assert!(captured(&dir).contains(&s16le(&vec![0.1; 600_000])));
    }

    #[test]
    fn stop_sends_term_within_a_tick_without_draining() {
        let dir = TempDir::new("stop-latency");
        let log = dir.path().join("log");
        let player = dir.script(
            "not-reading",
            &format!(
                "#!/bin/sh\ntrap 'echo killed >> {l}; kill $!; exit 0' TERM\necho start >> {l}\nsleep 100 &\nwait\necho drained >> {l}\n",
                l = log.display()
            ),
        );
        // More than a pipe holds, so playback is parked in poll when stopped.
        let (engine, _release) = then_hold(vec![0.1; 100_000]);
        let (stream, rx) = start(engine, &player);
        wait_for("player started", Duration::from_secs(5), || {
            (log_lines(&log, "start").len() == 1).then_some(())
        });
        std::thread::sleep(Duration::from_millis(50));

        let stopped_at = Instant::now();
        drop(stream);
        wait_for("killed", Duration::from_secs(1), || {
            (!log_lines(&log, "killed").is_empty()).then_some(())
        });
        let latency = stopped_at.elapsed();
        assert!(latency < Duration::from_millis(50), "stop took {latency:?}");
        assert_eq!(outcome(&rx), Outcome::Stopped);
        assert!(log_lines(&log, "drained").is_empty());
    }

    #[test]
    fn stop_closes_stdin_after_term_so_a_term_ignoring_player_exits() {
        let dir = TempDir::new("ignore-term");
        let log = dir.path().join("log");
        let player = dir.script(
            "ignore-term",
            &format!(
                "#!/bin/sh\ntrap '' TERM\necho ready >> {l}\ncat > /dev/null\necho eof >> {l}\n",
                l = log.display()
            ),
        );
        let (_release, held) = std::sync::mpsc::channel::<()>();
        let held = Mutex::new(held);
        let ready = log.clone();
        let (reached_tx, reached) = std::sync::mpsc::channel();
        let reached_tx = Mutex::new(reached_tx);
        let engine = Scripted {
            batches: vec![vec![0.1; 24], vec![0.1; 24]],
            // TERM before the trap is installed would just kill the shell.
            before: Arc::new(move |i| match i {
                0 => wait_for("trap set", Duration::from_secs(5), || {
                    (log_lines(&ready, "ready").len() == 1).then_some(())
                }),
                _ => {
                    let _ = reached_tx.lock().unwrap().send(());
                    let _ = held.lock().unwrap().recv_timeout(Duration::from_secs(10));
                }
            }),
        };
        let (stream, rx) = start(engine, &player);
        reached
            .recv_timeout(Duration::from_secs(5))
            .expect("first batch sent");

        let stopped_at = Instant::now();
        drop(stream);
        wait_for("speech eof", Duration::from_millis(500), || {
            (log_lines(&log, "eof").len() == 1).then_some(())
        });
        assert!(stopped_at.elapsed() < Duration::from_millis(500));
        assert_eq!(outcome(&rx), Outcome::Stopped);
    }

    #[test]
    fn player_that_exits_nonzero_is_player_exited() {
        let dir = TempDir::new("exit-now");
        let player = dir.script("exit-now", "#!/bin/sh\nexit 1\n");
        let (_stream, rx) = start(batches(vec![vec![0.1; 24]]), &player);
        assert_eq!(outcome(&rx), Outcome::Failed("player exited".into()));
    }

    #[test]
    fn missing_player_is_player_exited() {
        let dir = TempDir::new("missing");
        let (_stream, rx) = start(batches(vec![vec![0.1]]), &dir.path().join("no-such-player"));
        assert_eq!(outcome(&rx), Outcome::Failed("player exited".into()));
    }

    #[test]
    fn stopped_before_any_pcm_is_not_an_error() {
        let dir = TempDir::new("early-stop");
        let (engine, release) = gated(vec![vec![0.1; 24]], 0);
        let (stream, rx) = start(engine, &echo_player(&dir));
        drop(stream);
        drop(release);
        assert_eq!(outcome(&rx), Outcome::Stopped);
    }

    #[test]
    fn synthesis_stops_pulling_once_playback_is_gone() {
        let dir = TempDir::new("gone");
        let pulled = Arc::new(Mutex::new(0));
        let seen = pulled.clone();
        let synth = Synth::spawn(
            Box::new(Scripted {
                batches: vec![vec![0.1; 24]; 100],
                before: Arc::new(move |_| *seen.lock().unwrap() += 1),
            }),
            never_loads(),
            REST_AFTER,
        );
        let run = |player: &Path| {
            let (tx, rx) = std::sync::mpsc::channel();
            let stream =
                Stream::start(text(), config(player), &synth, move |o| tx.send(o).unwrap());
            (stream, rx)
        };
        // Kept alive, so only the closed PCM channel can end its synthesis.
        let (_gone, rx) = run(&dir.path().join("no-such-player"));
        assert_eq!(outcome(&rx), Outcome::Failed("player exited".into()));
        // Jobs run in order: once this one finishes, the first has ended.
        let (_next, rx) = run(&echo_player(&dir));
        assert_eq!(outcome(&rx), Outcome::Finished);
        let first = *pulled.lock().unwrap() - 100;
        assert!(first <= PCM_QUEUE + 1, "pulled {first} batches");
    }

    #[test]
    fn engine_rests_once_per_quiet_spell_after_speech() {
        struct Rests(Arc<Mutex<usize>>);
        impl Engine for Rests {
            fn speak<'a>(&'a mut self, _: &'a Utterance, _: &'a StopToken) -> Audio<'a> {
                Box::new(std::iter::once(Ok(vec![0.1; 24])))
            }
            fn rest(&mut self) {
                *self.0.lock().unwrap() += 1;
            }
        }
        let quiet = Duration::from_millis(100);
        let dir = TempDir::new("rest");
        let rests = Arc::new(Mutex::new(0));
        let synth = Synth::spawn(Box::new(Rests(rests.clone())), never_loads(), quiet);
        let config = config(&echo_player(&dir));
        let count = || *rests.lock().unwrap();
        std::thread::sleep(quiet * 3);
        assert_eq!(count(), 0, "no rest before any speech");
        for want in 1..=2 {
            let (tx, rx) = std::sync::mpsc::channel();
            let _stream =
                Stream::start(text(), config.clone(), &synth, move |o| tx.send(o).unwrap());
            assert_eq!(outcome(&rx), Outcome::Finished);
            wait_for("rest", Duration::from_secs(5), || {
                (count() == want).then_some(())
            });
            std::thread::sleep(quiet * 3);
            assert_eq!(count(), want, "one rest per quiet spell");
        }
    }

    #[test]
    fn engine_panic_becomes_internal_error_and_synth_keeps_serving() {
        let dir = TempDir::new("panic");
        let synth = Synth::spawn(Box::new(Panics), never_loads(), REST_AFTER);
        let config = config(&echo_player(&dir));
        for _ in 0..2 {
            let (tx, rx) = std::sync::mpsc::channel();
            let _stream =
                Stream::start(text(), config.clone(), &synth, move |o| tx.send(o).unwrap());
            assert_eq!(
                outcome(&rx),
                Outcome::Failed("internal error: odd input".into())
            );
        }
    }

    #[test]
    fn a_failure_is_notified_before_it_is_reported() {
        let dir = TempDir::new("notify-player");
        let (_stream, rx) = start_notified(
            batches(vec![vec![0.1]]),
            &dir.path().join("no-such-player"),
            &dir,
        );
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            (
                Outcome::Failed("player exited".into()),
                "error: player exited\n".into()
            )
        );

        let dir = TempDir::new("notify-engine");
        let (_stream, rx) = start_notified(Panics, &echo_player(&dir), &dir);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            (
                Outcome::Failed("internal error: odd input".into()),
                "error: internal error: odd input\n".into()
            )
        );
    }

    #[test]
    fn finished_and_stopped_are_never_notified() {
        let dir = TempDir::new("notify-finished");
        let (_stream, rx) = start_notified(batches(vec![vec![0.1]]), &echo_player(&dir), &dir);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            (Outcome::Finished, String::new())
        );

        let dir = TempDir::new("notify-stopped");
        let (engine, release) = gated(vec![vec![0.1; 24]], 0);
        let (stream, rx) = start_notified(engine, &echo_player(&dir), &dir);
        drop(stream);
        drop(release);
        assert_eq!(
            rx.recv_timeout(Duration::from_secs(10)).unwrap(),
            (Outcome::Stopped, String::new())
        );
    }

    #[test]
    fn stopped_wins_over_every_outcome() {
        let failed = || Outcome::Failed("player exited".into());
        assert_eq!(settle(failed(), true), Outcome::Stopped);
        assert_eq!(settle(Outcome::Finished, true), Outcome::Stopped);
        assert_eq!(settle(failed(), false), failed());
        assert_eq!(settle(Outcome::Finished, false), Outcome::Finished);
    }

    /// Counts what the synth thread does to the model.
    #[derive(Clone, Default)]
    struct Probe {
        drops: Arc<AtomicUsize>,
        rests: Arc<AtomicUsize>,
        loads: Arc<AtomicUsize>,
    }

    enum Fault {
        Error,
        Panic,
    }

    struct Tracked(Probe);

    impl Engine for Tracked {
        fn speak<'a>(&'a mut self, _: &'a Utterance, _: &'a StopToken) -> Audio<'a> {
            Box::new(std::iter::once(Ok(vec![0.1; 24])))
        }

        fn rest(&mut self) {
            self.0.rests.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Drop for Tracked {
        fn drop(&mut self) {
            self.0.drops.fetch_add(1, Ordering::SeqCst);
        }
    }

    impl Probe {
        fn count(counter: &Arc<AtomicUsize>) -> usize {
            counter.load(Ordering::SeqCst)
        }

        fn drops(&self) -> usize {
            Self::count(&self.drops)
        }

        fn rests(&self) -> usize {
            Self::count(&self.rests)
        }

        fn loads(&self) -> usize {
            Self::count(&self.loads)
        }

        /// A loader whose nth call (from 0) fails as `faults[n]` says, and
        /// builds a tracked engine otherwise.
        fn loader(&self, faults: Vec<Option<Fault>>) -> Loader {
            let probe = self.clone();
            Box::new(move || {
                let n = probe.loads.fetch_add(1, Ordering::SeqCst);
                match faults.get(n) {
                    Some(Some(Fault::Error)) => Err(LoadError("model missing".into())),
                    Some(Some(Fault::Panic)) => panic!("loader blew up"),
                    _ => Ok(Box::new(Tracked(probe.clone()))),
                }
            })
        }

        /// A synth holding a tracked engine.
        fn synth(&self, faults: Vec<Option<Fault>>, rest_after: Duration) -> Synth {
            Synth::spawn(
                Box::new(Tracked(self.clone())),
                self.loader(faults),
                rest_after,
            )
        }
    }

    const LONG: Duration = Duration::from_secs(600);

    /// One press with the model free to idle for `unload_after`.
    fn press(synth: &Synth, dir: &TempDir, unload_after: Option<Duration>) -> Outcome {
        let config = Config {
            unload_after: unload_after.map_or(UnloadAfter::NEVER, UnloadAfter::from_duration),
            ..config(&echo_player(dir))
        };
        let (tx, rx) = std::sync::mpsc::channel();
        let _stream = Stream::start(text(), config, synth, move |o| tx.send(o).unwrap());
        outcome(&rx)
    }

    fn wait_until(what: &str, check: impl Fn() -> bool) {
        wait_for(what, Duration::from_secs(5), || check().then_some(()));
    }

    #[test]
    fn model_unloads_after_the_idle_time_and_the_next_press_loads_it_once() {
        let dir = TempDir::new("unload");
        let probe = Probe::default();
        let synth = probe.synth(vec![], LONG);
        let wait = Some(Duration::from_millis(50));
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(probe.loads(), 0);
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        assert_eq!(probe.loads(), 1);
        wait_until("second unload", || probe.drops() == 2);
        assert_eq!(probe.loads(), 1, "an unloaded model is not reloaded idle");
    }

    #[test]
    fn model_stays_loaded_when_the_press_sets_no_unload() {
        let dir = TempDir::new("no-unload");
        let probe = Probe::default();
        let synth = probe.synth(vec![], Duration::from_millis(30));
        assert_eq!(press(&synth, &dir, None), Outcome::Finished);
        wait_until("rest", || probe.rests() == 1);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!((probe.drops(), probe.loads()), (0, 0));
    }

    #[test]
    fn unload_due_before_the_rest_skips_the_rest() {
        let dir = TempDir::new("unload-first");
        let probe = Probe::default();
        let synth = probe.synth(vec![], Duration::from_millis(300));
        let wait = Some(Duration::from_millis(50));
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        wait_until("unload", || probe.drops() == 1);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(probe.rests(), 0);
    }

    #[test]
    fn rest_comes_first_when_it_is_due_before_the_unload() {
        let dir = TempDir::new("rest-first");
        let probe = Probe::default();
        let synth = probe.synth(vec![], Duration::from_millis(30));
        let wait = Some(Duration::from_millis(300));
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        wait_until("rest", || probe.rests() == 1);
        assert_eq!(probe.drops(), 0, "rested, not yet unloaded");
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(probe.rests(), 1);
    }

    #[test]
    fn a_failed_load_fails_that_press_and_the_next_press_loads_again() {
        let dir = TempDir::new("load-error");
        let probe = Probe::default();
        let synth = probe.synth(vec![Some(Fault::Error)], LONG);
        let wait = Some(Duration::from_millis(30));
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(
            press(&synth, &dir, wait),
            Outcome::Failed("model missing".into())
        );
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        assert_eq!(probe.loads(), 2);
    }

    #[test]
    fn a_panicking_load_fails_that_press_and_the_synth_thread_lives() {
        let dir = TempDir::new("load-panic");
        let probe = Probe::default();
        let synth = probe.synth(vec![Some(Fault::Panic)], LONG);
        let wait = Some(Duration::from_millis(30));
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(
            press(&synth, &dir, wait),
            Outcome::Failed("internal error: loader blew up".into())
        );
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
    }

    #[test]
    fn a_stopped_job_does_not_load_the_model() {
        let dir = TempDir::new("stopped-unloaded");
        let probe = Probe::default();
        let synth = probe.synth(vec![], LONG);
        let wait = Some(Duration::from_millis(30));
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        wait_until("unload", || probe.drops() == 1);
        let stop = StopToken::default();
        stop.fire();
        let (pcm, _played) = std::sync::mpsc::sync_channel(PCM_QUEUE);
        let utterance = Utterance {
            text: text(),
            voice: Config::defaults().voice,
            speed: Config::defaults().speed,
            delivery: Delivery::Live,
        };
        let skipped = Job {
            utterance,
            stop,
            pcm,
            unload_after: wait,
        };
        synth.jobs.send(skipped).unwrap();
        // Jobs run in order: once this one finishes, the skipped one has passed.
        assert_eq!(press(&synth, &dir, wait), Outcome::Finished);
        assert_eq!(probe.loads(), 1);
    }
}
