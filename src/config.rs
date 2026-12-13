//! Paths from the environment and the typed config.

use std::fmt;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::time::Duration;

use clap::ValueEnum;
use toml_edit::{DocumentMut, Item, Value};

use crate::exec::Argv;
use crate::voices::VoiceName;

/// Resolved once per process. Every Omatalk env var is read here; the only
/// other env read is ort's own `ORT_DYLIB_PATH`, in `speech::kokoro`.
pub struct Paths {
    /// `$OMATALK_SOCKET`, else `${XDG_RUNTIME_DIR:-/run/user/$UID}/omatalk/omatalk.sock`.
    /// The plugin computes the same path independently.
    pub socket: PathBuf,
    /// `$OMATALK_CONFIG`, else `~/.config/omatalk/config.toml`.
    pub config: PathBuf,
    /// `$OMATALK_MODELS`, else `~/.local/share/omatalk/models`.
    pub models: PathBuf,
    /// `OMATALK_TEST_FAKE_ENGINE` set: the Daemon skips model, lexicon, and
    /// dlopen, and synthesizes silence. The black-box tests' seam.
    pub fake_engine: bool,
    /// `OMATALK_TEST_MINUTE_MS`, a positive integer: how long the Daemon counts
    /// one minute of `unload_after_min`, so lifecycle tests wait milliseconds.
    /// Anything else leaves the real 60 s, as for the fake-engine seam.
    pub minute: Duration,
}

impl Paths {
    pub fn from_env() -> Paths {
        let var = |name: &str| {
            std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .map(PathBuf::from)
        };
        let home = var("HOME").unwrap_or_default();
        // SAFETY: getuid has no preconditions and cannot fail.
        let runtime = var("XDG_RUNTIME_DIR")
            .unwrap_or_else(|| format!("/run/user/{}", unsafe { libc::getuid() }).into());
        Paths {
            socket: var("OMATALK_SOCKET").unwrap_or_else(|| runtime.join("omatalk/omatalk.sock")),
            config: var("OMATALK_CONFIG")
                .unwrap_or_else(|| home.join(".config/omatalk/config.toml")),
            models: var("OMATALK_MODELS")
                .unwrap_or_else(|| home.join(".local/share/omatalk/models")),
            fake_engine: var("OMATALK_TEST_FAKE_ENGINE").is_some(),
            minute: var("OMATALK_TEST_MINUTE_MS")
                .and_then(|ms| ms.to_str()?.parse().ok())
                .filter(|&ms| ms > 0)
                .map_or(UnloadAfter::MINUTE, Duration::from_millis),
        }
    }
}

/// The effective config: defaults overlaid with config.toml. Re-read at every
/// Utterance start (by the connection thread, never by the actor), and on
/// `reload`.
#[derive(Clone, Debug)]
pub struct Config {
    pub voice: VoiceName,
    pub speed: Speed,
    pub capture_primary: Argv,
    pub capture_clipboard: Argv,
    /// pw-cat-compatible: raw s16le mono on stdin. The Daemon appends
    /// `--rate 24000 --channels 1 -`.
    pub player: Argv,
    /// The message is appended as the last argument.
    pub notify: Argv,
    /// pactl-compatible. The Daemon appends `get-default-sink`, then
    /// `list sinks short`.
    pub sink_probe: Argv,
    pub wake_lead: WakeLead,
    pub unload_after: UnloadAfter,
    /// Pause MPRIS players that are playing when speech starts, and resume
    /// them when it ends.
    pub pause_media: bool,
    /// busctl-compatible, already on the session bus.
    pub media_bus: Argv,
}

impl Config {
    /// `tests/site.rs` pins voice and speed against the site snippet, and
    /// `tests/cli.rs` pins every key against the README Config table.
    pub fn defaults() -> Config {
        let argv = |words: &[&str]| {
            Argv::new(words.iter().map(|w| w.to_string()).collect()).expect("non-empty")
        };
        Config {
            voice: VoiceName::parse("af_heart").expect("valid default voice"),
            speed: Speed(1.0),
            capture_primary: argv(&["wl-paste", "--primary"]),
            capture_clipboard: argv(&["wl-paste"]),
            player: argv(&["pw-cat", "-p", "--raw", "--format", "s16"]),
            notify: argv(&["notify-send", "Omatalk"]),
            sink_probe: argv(&["pactl"]),
            wake_lead: WakeLead::DEFAULT,
            unload_after: UnloadAfter::NEVER,
            pause_media: true,
            media_bus: argv(&["busctl", "--user"]),
        }
    }

    /// `load` with a minute of `unload_after_min` counted as `minute`, which
    /// is how the Daemon reads it at start, at each press, and on reload.
    pub fn load_scaled(path: &Path, minute: Duration) -> Result<Config, ConfigError> {
        let mut config = Config::load(path)?;
        config.unload_after = config.unload_after.with_minute(minute);
        Ok(config)
    }

    /// A missing file is the defaults. Unknown keys are ignored (hand-edited
    /// files survive upgrades). A malformed file or a bad value is an error;
    /// it never crashes the Daemon (a known Python bug).
    pub fn load(path: &Path) -> Result<Config, ConfigError> {
        let doc = match read_document(path) {
            Ok(Some(doc)) => doc,
            Ok(None) => return Ok(Config::defaults()),
            Err(e) => return Err(ConfigError(e.to_string())),
        };
        let mut config = Config::defaults();
        for (key, item) in doc.iter() {
            let bad = |what: &str| ConfigError(format!("{key} must be {what}"));
            match key {
                "voice" => {
                    config.voice = item
                        .as_str()
                        .and_then(VoiceName::parse)
                        .ok_or_else(|| bad("a voice name"))?;
                }
                "speed" => {
                    let raw = match (item.as_float(), item.as_integer()) {
                        (Some(f), _) => f as f32,
                        (_, Some(i)) => i as f32,
                        _ => return Err(bad("a number")),
                    };
                    config.speed = Speed::new(raw).ok_or_else(|| bad(Speed::RANGE))?;
                }
                "lang" => {
                    item.as_str().ok_or_else(|| bad("a string"))?;
                }
                "wake_lead_ms" => {
                    config.wake_lead = item
                        .as_integer()
                        .and_then(WakeLead::new)
                        .ok_or_else(|| bad(WakeLead::RANGE))?;
                }
                "unload_after_min" => {
                    config.unload_after = item
                        .as_integer()
                        .and_then(UnloadAfter::new)
                        .ok_or_else(|| bad(UnloadAfter::RANGE))?;
                }
                "pause_media" => {
                    config.pause_media = item.as_bool().ok_or_else(|| bad("true or false"))?;
                }
                "capture_primary" | "capture_clipboard" | "player" | "notify" | "sink_probe"
                | "media_bus" => {
                    let argv = item
                        .as_array()
                        .and_then(|a| {
                            a.iter()
                                .map(|v| v.as_str().map(str::to_owned))
                                .collect::<Option<Vec<_>>>()
                        })
                        .and_then(Argv::new)
                        .ok_or_else(|| bad("a non-empty list of strings"))?;
                    match key {
                        "capture_primary" => config.capture_primary = argv,
                        "capture_clipboard" => config.capture_clipboard = argv,
                        "player" => config.player = argv,
                        "notify" => config.notify = argv,
                        "media_bus" => config.media_bus = argv,
                        _ => config.sink_probe = argv,
                    }
                }
                _ => {}
            }
        }
        Ok(config)
    }

    /// `config get --json`: one line, every key, speed as a JSON number.
    pub fn to_json(&self) -> String {
        let map = self
            .entries()
            .into_iter()
            .map(|(k, v)| (k.to_owned(), v))
            .collect();
        serde_json::Value::Object(map).to_string()
    }

    /// `config get`: `key = value` lines sorted by key.
    pub fn to_lines(&self) -> Vec<String> {
        let mut entries = self.entries();
        entries.sort_by_key(|(k, _)| *k);
        entries
            .into_iter()
            .map(|(k, v)| match v {
                serde_json::Value::String(s) => format!("{k} = {s}"),
                other => format!("{k} = {other}"),
            })
            .collect()
    }

    fn entries(&self) -> Vec<(&'static str, serde_json::Value)> {
        let argv = |a: &Argv| serde_json::Value::from(a.words().collect::<Vec<_>>());
        vec![
            ("voice", self.voice.as_str().into()),
            ("speed", self.speed.as_f64().into()),
            ("lang", LANG.into()),
            ("capture_primary", argv(&self.capture_primary)),
            ("capture_clipboard", argv(&self.capture_clipboard)),
            ("player", argv(&self.player)),
            ("notify", argv(&self.notify)),
            ("sink_probe", argv(&self.sink_probe)),
            ("wake_lead_ms", self.wake_lead.millis().into()),
            ("unload_after_min", self.unload_after.minutes().into()),
            ("pause_media", self.pause_media.into()),
            ("media_bus", argv(&self.media_bus)),
        ]
    }
}

/// Utterance speed multiplier, `Speed::MIN` to `Speed::MAX` inclusive.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Speed(f32);

impl Speed {
    pub const MIN: f32 = 0.5;
    pub const MAX: f32 = 2.0;
    pub const NORMAL: Speed = Speed(1.0);
    /// `MIN` and `MAX` as the error texts spell them.
    const RANGE: &str = "between 0.5 and 2.0";

    /// Accepts `1`, `1.0`, `1.25`. Error Display is the exact stderr line.
    pub fn parse(raw: &str) -> Result<Speed, SetError> {
        let value: f32 = raw
            .trim()
            .parse()
            .map_err(|_| SetError::SpeedNotNumber(raw.to_owned()))?;
        Speed::new(value).ok_or_else(|| SetError::SpeedOutOfRange(raw.to_owned()))
    }

    fn new(value: f32) -> Option<Speed> {
        (Self::MIN..=Self::MAX)
            .contains(&value)
            .then_some(Speed(value))
    }

    pub fn get(self) -> f32 {
        self.0
    }

    /// TOML and JSON store f64; go through the f32's shortest decimal so 1.1
    /// is written `1.1`, not `1.100000023841858`.
    fn as_f64(self) -> f64 {
        self.0
            .to_string()
            .parse()
            .expect("f32 Display parses as f64")
    }
}

/// Silence played before speech when the default sink is a suspended
/// Bluetooth or HDMI sink, 0 to `WakeLead::MAX_MS` whole milliseconds. Zero
/// disables it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WakeLead(Duration);

impl WakeLead {
    /// Measured on a Bluetooth speaker: 600 ms of lead is clean, 400 ms clips;
    /// the 650 default adds margin.
    const DEFAULT: WakeLead = WakeLead(Duration::from_millis(650));
    /// Past two seconds the lead is a delay nobody wants.
    const MAX_MS: i64 = 2000;
    /// `MAX_MS` as the error texts spell it.
    const RANGE: &str = "an integer between 0 and 2000";

    /// Accepts whole milliseconds. Error Display is the exact stderr line.
    pub fn parse(raw: &str) -> Result<WakeLead, SetError> {
        raw.trim()
            .parse()
            .ok()
            .and_then(WakeLead::new)
            .ok_or_else(|| SetError::WakeLead(raw.to_owned()))
    }

    fn new(ms: i64) -> Option<WakeLead> {
        (0..=Self::MAX_MS)
            .contains(&ms)
            .then(|| WakeLead(Duration::from_millis(ms as u64)))
    }

    pub fn get(self) -> Duration {
        self.0
    }

    fn millis(self) -> i64 {
        self.0.as_millis() as i64
    }
}

/// Minutes of idle time after which the Daemon unloads the model, 0 to
/// `UnloadAfter::MAX_MIN` whole minutes. Zero never unloads.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UnloadAfter {
    min: i64,
    minute: Duration,
}

impl UnloadAfter {
    pub const NEVER: UnloadAfter = UnloadAfter::whole(0);
    const MINUTE: Duration = Duration::from_secs(60);
    const MAX_MIN: i64 = 60;
    const RANGE: &str = "an integer between 0 and 60";

    const fn whole(min: i64) -> UnloadAfter {
        UnloadAfter {
            min,
            minute: UnloadAfter::MINUTE,
        }
    }

    pub fn parse(raw: &str) -> Result<UnloadAfter, SetError> {
        raw.trim()
            .parse()
            .ok()
            .and_then(UnloadAfter::new)
            .ok_or_else(|| SetError::UnloadAfter(raw.to_owned()))
    }

    fn new(min: i64) -> Option<UnloadAfter> {
        (0..=Self::MAX_MIN)
            .contains(&min)
            .then(|| UnloadAfter::whole(min))
    }

    /// Counts each minute as `minute` (`Paths::minute`). The Daemon applies
    /// it wherever it reads the config.
    pub fn with_minute(self, minute: Duration) -> UnloadAfter {
        UnloadAfter { minute, ..self }
    }

    /// `None` when the model never unloads.
    pub fn get(self) -> Option<Duration> {
        (self.min > 0).then(|| self.minute * self.min as u32)
    }

    fn minutes(self) -> i64 {
        self.min
    }
}

/// The only lexicon the misaki port carries. Any `lang` string loads as
/// en-us: a hand-edited `lang = "en-gb"` from v0.5 must not silence every
/// press, and British text through the US lexicon still reads correctly.
const LANG: &str = "en-us";

/// The keys `config set` accepts, in the order help lists them. Only the
/// user-facing keys are settable; the command lists are edited in config.toml
/// by hand.
#[derive(Clone, Copy, Debug, PartialEq, ValueEnum)]
#[value(rename_all = "snake_case")]
pub enum SettableKey {
    Voice,
    Speed,
    PauseMedia,
    WakeLeadMs,
    UnloadAfterMin,
}

/// One accepted `config set`.
pub enum Setting {
    Voice(VoiceName),
    Speed(Speed),
    PauseMedia(bool),
    WakeLead(WakeLead),
    UnloadAfter(UnloadAfter),
}

impl Setting {
    /// Parses `config set <key> <value>`; `voice` is checked against the
    /// voices archive via `voices::known`.
    pub fn parse(models: &Path, key: SettableKey, raw: &str) -> Result<Setting, SetError> {
        match key {
            SettableKey::Voice => crate::voices::known(models, raw)
                .map(Setting::Voice)
                .map_err(SetError::Voice),
            SettableKey::Speed => Speed::parse(raw).map(Setting::Speed),
            SettableKey::PauseMedia => raw
                .trim()
                .parse()
                .map(Setting::PauseMedia)
                .map_err(|_| SetError::PauseMedia(raw.to_owned())),
            SettableKey::WakeLeadMs => WakeLead::parse(raw).map(Setting::WakeLead),
            SettableKey::UnloadAfterMin => UnloadAfter::parse(raw).map(Setting::UnloadAfter),
        }
    }

    fn key(&self) -> SettableKey {
        match self {
            Setting::Voice(_) => SettableKey::Voice,
            Setting::Speed(_) => SettableKey::Speed,
            Setting::PauseMedia(_) => SettableKey::PauseMedia,
            Setting::WakeLead(_) => SettableKey::WakeLeadMs,
            Setting::UnloadAfter(_) => SettableKey::UnloadAfterMin,
        }
    }

    /// Writes exactly this key into config.toml. Every other byte (comments,
    /// ordering, keys it did not set) is preserved; a key left at its default
    /// is never written. Creates the file and its parent if missing. Atomic:
    /// temp file + rename, keeping the old file's mode. Speed is always
    /// written as a float (`1.0`), and the wake lead and unload wait as integers.
    pub fn write(&self, path: &Path) -> io::Result<()> {
        let path = link_target(path)?;
        let mut doc = read_document(&path)?.unwrap_or_default();
        let mut value = match self {
            Setting::Voice(v) => Value::from(v.as_str()),
            Setting::Speed(s) => Value::from(s.as_f64()),
            Setting::PauseMedia(on) => Value::from(*on),
            Setting::WakeLead(lead) => Value::from(lead.millis()),
            Setting::UnloadAfter(wait) => Value::from(wait.minutes()),
        };
        let key = self.key().to_possible_value().expect("no skipped keys");
        let key = key.get_name();
        if let Some(old) = doc.get(key).and_then(Item::as_value) {
            *value.decor_mut() = old.decor().clone();
        }
        doc[key] = Item::Value(value);

        let dir = path.parent().unwrap_or(Path::new("."));
        fs::create_dir_all(dir)?;
        let name = path.file_name().unwrap_or_default().to_string_lossy();
        let tmp = dir.join(format!(".{name}.{}.tmp", std::process::id()));
        fs::write(&tmp, doc.to_string())?;
        let kept_mode = match fs::metadata(&path) {
            Ok(old) => fs::set_permissions(&tmp, old.permissions()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e),
        };
        kept_mode
            .and_then(|()| fs::rename(&tmp, &path))
            .inspect_err(|_| {
                let _ = fs::remove_file(&tmp);
            })
    }
}

/// Where a write must land so a dotfiles symlink stays a symlink: `path` with
/// every symlink followed, even when the final target does not exist yet.
fn link_target(path: &Path) -> io::Result<PathBuf> {
    let mut path = path.to_owned();
    for _ in 0..40 {
        match fs::symlink_metadata(&path) {
            Ok(meta) if meta.file_type().is_symlink() => {
                let target = fs::read_link(&path)?;
                path = path.parent().unwrap_or(Path::new("")).join(target);
            }
            _ => return Ok(path),
        }
    }
    Err(io::Error::from_raw_os_error(libc::ELOOP))
}

/// `None` when the file does not exist.
fn read_document(path: &Path) -> io::Result<Option<DocumentMut>> {
    let text = match fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e),
    };
    text.parse::<DocumentMut>()
        .map(Some)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e.message().to_owned()))
}

/// Every `config set` failure; Display is the one stderr line the panel shows.
#[derive(Debug)]
pub enum SetError {
    Voice(crate::voices::VoiceError),
    SpeedNotNumber(String),
    SpeedOutOfRange(String),
    WakeLead(String),
    UnloadAfter(String),
    PauseMedia(String),
}

impl fmt::Display for SetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            SetError::Voice(e) => e.fmt(f),
            SetError::SpeedNotNumber(r) => write!(f, "{r}: speed must be a number"),
            SetError::SpeedOutOfRange(r) => write!(f, "{r}: speed must be {}", Speed::RANGE),
            SetError::WakeLead(r) => write!(f, "{r}: wake_lead_ms must be {}", WakeLead::RANGE),
            SetError::UnloadAfter(r) => {
                write!(f, "{r}: unload_after_min must be {}", UnloadAfter::RANGE)
            }
            SetError::PauseMedia(r) => write!(f, "{r}: pause_media must be true or false"),
        }
    }
}

/// Display is the notify text after `error: `, e.g. `config.toml: speed must be between 0.5 and 2.0`.
#[derive(Debug)]
pub struct ConfigError(pub String);

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "config.toml: {}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testutil::TempDir;

    #[test]
    fn speed_parse_accepts_integer_and_float() {
        assert_eq!(Speed::parse("1").unwrap().get(), 1.0);
        assert_eq!(Speed::parse("1.0").unwrap().get(), 1.0);
        assert_eq!(Speed::parse("0.5").unwrap().get(), 0.5);
        assert_eq!(Speed::parse("2").unwrap().get(), 2.0);
        assert_eq!(Speed::parse("1.25").unwrap().get(), 1.25);
    }

    #[test]
    fn speed_parse_errors_are_the_stderr_lines() {
        assert_eq!(
            Speed::parse("fast").unwrap_err().to_string(),
            "fast: speed must be a number"
        );
        assert_eq!(
            Speed::parse("2.1").unwrap_err().to_string(),
            "2.1: speed must be between 0.5 and 2.0"
        );
        assert_eq!(
            Speed::parse("0.4").unwrap_err().to_string(),
            "0.4: speed must be between 0.5 and 2.0"
        );
        assert_eq!(
            Speed::parse("nan").unwrap_err().to_string(),
            "nan: speed must be between 0.5 and 2.0"
        );
    }

    #[test]
    fn set_speed_preserves_other_keys_comments_and_order() {
        let dir = TempDir::new("config-set");
        let path = dir.path().join("config.toml");
        let before = "# my omatalk\nvoice = \"af_bella\" # favourite\n\n# slower please\nspeed = 0.9 # note\nplayer = [\"custom\", \"--flag\"]\nunknown_key = true\n";
        fs::write(&path, before).unwrap();

        Setting::Speed(Speed::parse("1").unwrap())
            .write(&path)
            .unwrap();

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            before.replace("speed = 0.9", "speed = 1.0")
        );
    }

    #[test]
    fn set_voice_appends_only_that_key_to_a_missing_file() {
        let dir = TempDir::new("config-new");
        let path = dir.path().join("nested/config.toml");
        Setting::Voice(VoiceName::parse("af_bella").unwrap())
            .write(&path)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "voice = \"af_bella\"\n");
    }

    #[test]
    fn set_speed_writes_shortest_float() {
        let dir = TempDir::new("config-float");
        let path = dir.path().join("config.toml");
        Setting::Speed(Speed::parse("1.1").unwrap())
            .write(&path)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "speed = 1.1\n");
    }

    #[test]
    fn set_wake_lead_and_pause_media_write_typed_values() {
        let dir = TempDir::new("config-typed");
        let path = dir.path().join("config.toml");
        let models = dir.path();
        for (key, raw) in [
            (SettableKey::WakeLeadMs, " 350 "),
            (SettableKey::PauseMedia, "false"),
        ] {
            Setting::parse(models, key, raw)
                .unwrap()
                .write(&path)
                .unwrap();
        }
        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "wake_lead_ms = 350\npause_media = false\n"
        );
        let config = Config::load(&path).unwrap();
        assert_eq!(config.wake_lead.get(), Duration::from_millis(350));
        assert!(!config.pause_media);
    }

    #[test]
    fn load_overlays_defaults_and_accepts_integer_speed() {
        let dir = TempDir::new("config-load");
        let path = dir.path().join("config.toml");
        fs::write(&path, "speed = 2\nplayer = [\"p\"]\nextra = 1\n").unwrap();
        let config = Config::load(&path).unwrap();
        assert_eq!(config.speed.get(), 2.0);
        assert_eq!(config.player, Argv::new(vec!["p".into()]).unwrap());
        assert_eq!(config.voice.as_str(), "af_heart");
    }

    #[test]
    fn load_reads_wake_lead_and_sink_probe() {
        let dir = TempDir::new("config-wake");
        let path = dir.path().join("config.toml");
        assert_eq!(
            Config::defaults().wake_lead.get(),
            Duration::from_millis(650)
        );
        for ms in [0, 350, 2000] {
            fs::write(
                &path,
                format!("wake_lead_ms = {ms}\nsink_probe = [\"probe\"]\n"),
            )
            .unwrap();
            let config = Config::load(&path).unwrap();
            assert_eq!(config.wake_lead.get(), Duration::from_millis(ms));
            assert_eq!(config.sink_probe, Argv::new(vec!["probe".into()]).unwrap());
        }
    }

    #[test]
    fn unload_after_defaults_to_never_and_loads_whole_minutes() {
        let dir = TempDir::new("config-unload");
        let path = dir.path().join("config.toml");
        assert_eq!(Config::defaults().unload_after.get(), None);
        assert_eq!(Config::load(&path).unwrap().unload_after.get(), None);
        for (min, want) in [(0, None), (1, Some(60)), (60, Some(3600))] {
            fs::write(&path, format!("unload_after_min = {min}\n")).unwrap();
            let config = Config::load(&path).unwrap();
            assert_eq!(config.unload_after.get(), want.map(Duration::from_secs));
        }
    }

    #[test]
    fn with_minute_rescales_the_wait_and_keeps_the_config_value() {
        let wait = UnloadAfter::parse("3")
            .unwrap()
            .with_minute(Duration::from_millis(200));
        assert_eq!(wait.get(), Some(Duration::from_millis(600)));
        assert_eq!(wait.minutes(), 3);
        assert_eq!(
            UnloadAfter::NEVER
                .with_minute(Duration::from_millis(200))
                .get(),
            None
        );
    }

    #[test]
    fn set_unload_after_writes_an_integer_and_rejects_out_of_range() {
        let dir = TempDir::new("config-unload-set");
        let path = dir.path().join("config.toml");
        Setting::parse(dir.path(), SettableKey::UnloadAfterMin, " 5 ")
            .unwrap()
            .write(&path)
            .unwrap();
        assert_eq!(fs::read_to_string(&path).unwrap(), "unload_after_min = 5\n");
        for raw in ["61", "-1", "2.5", "soon"] {
            let err = Setting::parse(dir.path(), SettableKey::UnloadAfterMin, raw)
                .err()
                .unwrap();
            assert_eq!(
                err.to_string(),
                format!("{raw}: unload_after_min must be an integer between 0 and 60")
            );
        }
        assert_eq!(fs::read_to_string(&path).unwrap(), "unload_after_min = 5\n");
    }

    #[test]
    fn load_reads_any_lang_as_en_us() {
        let dir = TempDir::new("config-lang");
        let path = dir.path().join("config.toml");
        fs::write(&path, "lang = \"en-gb\"\n").unwrap();
        assert_eq!(
            Config::load(&path).unwrap().to_json(),
            Config::defaults().to_json()
        );
    }

    #[test]
    fn load_rejects_malformed_and_bad_values_without_panicking() {
        let dir = TempDir::new("config-bad");
        let path = dir.path().join("config.toml");
        for (body, want) in [
            ("speed = \"fast\"\n", "config.toml: speed must be a number"),
            ("lang = 1\n", "config.toml: lang must be a string"),
            (
                "speed = 3.0\n",
                "config.toml: speed must be between 0.5 and 2.0",
            ),
            (
                "player = []\n",
                "config.toml: player must be a non-empty list of strings",
            ),
            (
                "wake_lead_ms = 2001\n",
                "config.toml: wake_lead_ms must be an integer between 0 and 2000",
            ),
            (
                "wake_lead_ms = -1\n",
                "config.toml: wake_lead_ms must be an integer between 0 and 2000",
            ),
            (
                "pause_media = \"yes\"\n",
                "config.toml: pause_media must be true or false",
            ),
            (
                "unload_after_min = 61\n",
                "config.toml: unload_after_min must be an integer between 0 and 60",
            ),
            (
                "unload_after_min = 1.5\n",
                "config.toml: unload_after_min must be an integer between 0 and 60",
            ),
            (
                "wake_lead_ms = 600.0\n",
                "config.toml: wake_lead_ms must be an integer between 0 and 2000",
            ),
        ] {
            fs::write(&path, body).unwrap();
            assert_eq!(Config::load(&path).unwrap_err().to_string(), want);
        }
        fs::write(&path, "voice = \n").unwrap();
        assert!(Config::load(&path).is_err());
        fs::write(&path, [0xff, 0xfe]).unwrap();
        assert!(Config::load(&path).is_err());
    }

    #[test]
    fn json_is_one_sorted_line_with_numeric_speed() {
        assert_eq!(
            Config::defaults().to_json(),
            r#"{"capture_clipboard":["wl-paste"],"capture_primary":["wl-paste","--primary"],"lang":"en-us","media_bus":["busctl","--user"],"notify":["notify-send","Omatalk"],"pause_media":true,"player":["pw-cat","-p","--raw","--format","s16"],"sink_probe":["pactl"],"speed":1.0,"unload_after_min":0,"voice":"af_heart","wake_lead_ms":650}"#
        );
    }
}
