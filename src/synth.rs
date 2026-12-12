//! The synth thread: the one owner of the engine. It runs each Stream's
//! synthesis in order, rests the engine after a quiet spell, and when the
//! press set an unload wait, drops the engine after it and loads it again
//! for the next job.

use std::panic::{self, AssertUnwindSafe};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, SyncSender};
use std::time::{Duration, Instant};

use crate::speech::{Engine, LoadError, SpeechError, StopToken, Utterance};

/// The panic hook in `daemon::serve` lets this thread's panics unwind into
/// `guarded`; a panic anywhere else aborts the process.
pub const SYNTH_THREAD: &str = "omatalk-synth";
/// Quiet time after the last synthesis before the engine rests.
pub const REST_AFTER: Duration = Duration::from_secs(60);

/// Handle to the single synth thread. Cloneable sender; the thread exits when
/// every handle is gone.
#[derive(Clone)]
pub struct Synth {
    jobs: Sender<Job>,
}

/// Builds the engine, at Daemon start and again after an unload.
pub type Loader = Box<dyn Fn() -> Result<Box<dyn Engine>, LoadError> + Send>;

/// One Stream's synthesis.
pub struct Job {
    pub utterance: Utterance,
    pub stop: StopToken,
    pub pcm: SyncSender<Pcm>,
    /// How long the model may idle after this job; `None` keeps it loaded.
    pub unload_after: Option<Duration>,
}

pub enum Pcm {
    Samples(Vec<f32>),
    End,
    Failed(SpeechError),
}

/// What the synth thread holds, from freshest to freed, with the quiet steps
/// still due.
enum Model {
    Hot {
        engine: Box<dyn Engine>,
        rest_at: Instant,
        unload_at: Option<Instant>,
    },
    Rested {
        engine: Box<dyn Engine>,
        unload_at: Option<Instant>,
    },
    Unloaded,
}

impl Model {
    /// When the next quiet step is due, or `None` to wait for a job.
    fn due(&self) -> Option<Instant> {
        match self {
            Model::Hot {
                rest_at, unload_at, ..
            } => Some(unload_at.map_or(*rest_at, |at| at.min(*rest_at))),
            Model::Rested { unload_at, .. } => *unload_at,
            Model::Unloaded => None,
        }
    }

    /// Takes the step that `due` timed. An unload due no later than the rest
    /// skips the rest.
    fn advance(self) -> Model {
        match self {
            Model::Hot {
                mut engine,
                rest_at,
                unload_at,
            } if unload_at.is_none_or(|at| rest_at < at) => {
                let _ = guarded(|| {
                    engine.rest();
                    Ok(())
                });
                Model::Rested { engine, unload_at }
            }
            Model::Hot { engine, .. } | Model::Rested { engine, .. } => {
                unload(engine);
                Model::Unloaded
            }
            Model::Unloaded => Model::Unloaded,
        }
    }

    /// The engine for the next job, loaded first when unloaded.
    fn take_or_load(self, load: &Loader) -> Result<Box<dyn Engine>, SpeechError> {
        match self {
            Model::Hot { engine, .. } | Model::Rested { engine, .. } => Ok(engine),
            Model::Unloaded => reload(load),
        }
    }
}

/// Frees the engine's memory: glibc keeps most of what the model held
/// until `malloc_trim` hands it back.
fn unload(engine: Box<dyn Engine>) {
    let _ = guarded(|| {
        drop(engine);
        Ok(())
    });
    // SAFETY: malloc_trim only returns free heap pages to the kernel.
    unsafe { libc::malloc_trim(0) };
    eprintln!("model unloaded");
}

fn reload(load: &Loader) -> Result<Box<dyn Engine>, SpeechError> {
    let started = Instant::now();
    let engine = guarded(|| load().map_err(|e| SpeechError(e.0)))?;
    eprintln!("model loaded in {} ms", started.elapsed().as_millis());
    Ok(engine)
}

/// Runs `work`, turning its panic into an `internal error`. The engine keeps
/// no state across jobs that a panic could corrupt, so odd input or a bad
/// load costs one Utterance, not the Daemon.
fn guarded<T>(work: impl FnOnce() -> Result<T, SpeechError>) -> Result<T, SpeechError> {
    panic::catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|panic| {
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

impl Synth {
    /// Moves the engine onto its own thread. Jobs run one at a time in order;
    /// a job whose token already fired is skipped without touching the engine.
    /// When no job follows a synthesis within `rest_after`, the engine rests
    /// once. When none follows within the last job's `unload_after`, the
    /// engine is dropped and `load` builds it again for the next job. Before
    /// the first job the engine counts as rested, and `unload_after` (from the
    /// config at Daemon start) times its first unload.
    pub fn spawn(
        engine: Box<dyn Engine>,
        load: Loader,
        rest_after: Duration,
        unload_after: Option<Duration>,
    ) -> Synth {
        let model = Model::Rested {
            engine,
            unload_at: unload_after.map(|wait| Instant::now() + wait),
        };
        let (jobs, rx) = std::sync::mpsc::channel();
        std::thread::Builder::new()
            .name(SYNTH_THREAD.into())
            .spawn(move || synth_loop(model, load, rx, rest_after))
            .expect("spawn synth thread");
        Synth { jobs }
    }

    pub fn send(&self, job: Job) {
        // The synth thread only exits with the process, so this cannot fail.
        let _ = self.jobs.send(job);
    }
}

fn synth_loop(mut model: Model, load: Loader, jobs: Receiver<Job>, rest_after: Duration) {
    loop {
        let next = match model.due() {
            None => jobs.recv().map_err(|_| RecvTimeoutError::Disconnected),
            Some(at) => jobs.recv_timeout(at.saturating_duration_since(Instant::now())),
        };
        let job = match next {
            Ok(job) => job,
            Err(RecvTimeoutError::Timeout) => {
                model = model.advance();
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => return,
        };
        if job.stop.is_fired() {
            continue;
        }
        let result;
        (model, result) = match model.take_or_load(&load) {
            Ok(mut engine) => {
                let result = synthesize(&mut *engine, &job);
                let now = Instant::now();
                let hot = Model::Hot {
                    engine,
                    rest_at: now + rest_after,
                    unload_at: job.unload_after.map(|wait| now + wait),
                };
                (hot, result)
            }
            // A failed load leaves the model unloaded, so the next job tries again.
            Err(e) => (Model::Unloaded, Err(e)),
        };
        let _ = job.pcm.send(match result {
            Ok(()) => Pcm::End,
            Err(e) => Pcm::Failed(e),
        });
    }
}

fn synthesize(engine: &mut dyn Engine, job: &Job) -> Result<(), SpeechError> {
    guarded(|| {
        let mut audio = engine.speak(&job.utterance, &job.stop);
        while !job.stop.is_fired() {
            let Some(samples) = audio.next() else { break };
            // A closed channel means playback is gone (player died or stop).
            if job.pcm.send(Pcm::Samples(samples?)).is_err() {
                break;
            }
        }
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Config;
    use crate::speech::fake::{Panics, never_loads};
    use crate::speech::{Audio, Delivery, Text};
    use crate::stream::PCM_QUEUE;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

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
        fn drops(&self) -> usize {
            self.drops.load(Ordering::SeqCst)
        }

        fn rests(&self) -> usize {
            self.rests.load(Ordering::SeqCst)
        }

        fn loads(&self) -> usize {
            self.loads.load(Ordering::SeqCst)
        }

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

        fn synth(&self, faults: Vec<Option<Fault>>, rest_after: Duration) -> Synth {
            Synth::spawn(
                Box::new(Tracked(self.clone())),
                self.loader(faults),
                rest_after,
                None,
            )
        }
    }

    const LONG: Duration = Duration::from_secs(600);

    fn job(stop: StopToken, pcm: SyncSender<Pcm>, unload_after: Option<Duration>) -> Job {
        let defaults = Config::defaults();
        Job {
            utterance: Utterance {
                text: Text::new("Hello.").unwrap(),
                voice: defaults.voice,
                speed: defaults.speed,
                delivery: Delivery::Live,
            },
            stop,
            pcm,
            unload_after,
        }
    }

    /// Runs one job to its end; `Err` carries the failure's text.
    fn press(synth: &Synth, unload_after: Option<Duration>) -> Result<(), String> {
        let (pcm, played) = std::sync::mpsc::sync_channel(PCM_QUEUE);
        synth.send(job(StopToken::default(), pcm, unload_after));
        loop {
            match played
                .recv_timeout(Duration::from_secs(10))
                .expect("synth answers")
            {
                Pcm::Samples(_) => {}
                Pcm::End => return Ok(()),
                Pcm::Failed(e) => return Err(e.0),
            }
        }
    }

    fn wait_until(what: &str, check: impl Fn() -> bool) {
        crate::testutil::wait_for(what, Duration::from_secs(5), || check().then_some(()));
    }

    #[test]
    fn engine_rests_once_per_quiet_spell_after_speech() {
        let quiet = Duration::from_millis(100);
        let probe = Probe::default();
        let synth = probe.synth(vec![], quiet);
        std::thread::sleep(quiet * 3);
        assert_eq!(probe.rests(), 0, "no rest before any speech");
        for want in 1..=2 {
            assert_eq!(press(&synth, None), Ok(()));
            wait_until("rest", || probe.rests() == want);
            std::thread::sleep(quiet * 3);
            assert_eq!(probe.rests(), want, "one rest per quiet spell");
        }
    }

    #[test]
    fn engine_panic_becomes_internal_error_and_synth_keeps_serving() {
        let synth = Synth::spawn(Box::new(Panics), never_loads(), REST_AFTER, None);
        for _ in 0..2 {
            assert_eq!(press(&synth, None), Err("internal error: odd input".into()));
        }
    }

    #[test]
    fn model_loaded_at_start_unloads_with_no_press() {
        let probe = Probe::default();
        let _synth = Synth::spawn(
            Box::new(Tracked(probe.clone())),
            probe.loader(vec![]),
            LONG,
            Some(Duration::from_millis(50)),
        );
        wait_until("unload", || probe.drops() == 1);
        assert_eq!((probe.loads(), probe.rests()), (0, 0));
    }

    #[test]
    fn model_unloads_after_the_idle_time_and_the_next_press_loads_it_once() {
        let probe = Probe::default();
        let synth = probe.synth(vec![], LONG);
        let wait = Some(Duration::from_millis(50));
        assert_eq!(press(&synth, wait), Ok(()));
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(probe.loads(), 0);
        assert_eq!(press(&synth, wait), Ok(()));
        assert_eq!(probe.loads(), 1);
        wait_until("second unload", || probe.drops() == 2);
        assert_eq!(probe.loads(), 1, "an unloaded model is not reloaded idle");
    }

    #[test]
    fn model_stays_loaded_when_the_press_sets_no_unload() {
        let probe = Probe::default();
        let synth = probe.synth(vec![], Duration::from_millis(30));
        assert_eq!(press(&synth, None), Ok(()));
        wait_until("rest", || probe.rests() == 1);
        std::thread::sleep(Duration::from_millis(200));
        assert_eq!((probe.drops(), probe.loads()), (0, 0));
    }

    #[test]
    fn unload_due_before_the_rest_skips_the_rest() {
        let probe = Probe::default();
        let synth = probe.synth(vec![], Duration::from_millis(300));
        assert_eq!(press(&synth, Some(Duration::from_millis(50))), Ok(()));
        wait_until("unload", || probe.drops() == 1);
        std::thread::sleep(Duration::from_millis(400));
        assert_eq!(probe.rests(), 0);
    }

    #[test]
    fn rest_comes_first_when_it_is_due_before_the_unload() {
        let probe = Probe::default();
        let synth = probe.synth(vec![], Duration::from_millis(30));
        assert_eq!(press(&synth, Some(Duration::from_millis(300))), Ok(()));
        wait_until("rest", || probe.rests() == 1);
        assert_eq!(probe.drops(), 0, "rested, not yet unloaded");
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(probe.rests(), 1);
    }

    #[test]
    fn a_failed_load_fails_that_press_and_the_next_press_loads_again() {
        let probe = Probe::default();
        let synth = probe.synth(vec![Some(Fault::Error)], LONG);
        let wait = Some(Duration::from_millis(30));
        assert_eq!(press(&synth, wait), Ok(()));
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(press(&synth, wait), Err("model missing".into()));
        assert_eq!(press(&synth, wait), Ok(()));
        assert_eq!(probe.loads(), 2);
    }

    #[test]
    fn a_panicking_load_fails_that_press_and_the_synth_thread_lives() {
        let probe = Probe::default();
        let synth = probe.synth(vec![Some(Fault::Panic)], LONG);
        let wait = Some(Duration::from_millis(30));
        assert_eq!(press(&synth, wait), Ok(()));
        wait_until("unload", || probe.drops() == 1);
        assert_eq!(
            press(&synth, wait),
            Err("internal error: loader blew up".into())
        );
        assert_eq!(press(&synth, wait), Ok(()));
    }

    #[test]
    fn a_stopped_job_does_not_load_the_model() {
        let probe = Probe::default();
        let synth = probe.synth(vec![], LONG);
        let wait = Some(Duration::from_millis(30));
        assert_eq!(press(&synth, wait), Ok(()));
        wait_until("unload", || probe.drops() == 1);
        let stop = StopToken::default();
        stop.fire();
        let (pcm, _played) = std::sync::mpsc::sync_channel(PCM_QUEUE);
        synth.send(job(stop, pcm, wait));
        assert_eq!(press(&synth, wait), Ok(()));
        assert_eq!(probe.loads(), 1);
    }
}
