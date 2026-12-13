mod common;

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{FAKES, System, TempDir, omatalk, read, run, write, write_voices_archive};

const FAKE_VOICES: [&str; 4] = ["af_heart", "af_bella", "am_test", "bf_other"];

#[test]
fn upgrade_is_not_a_command() {
    let sys = System::new();

    let result = run(omatalk(["upgrade"]).envs(sys.env()), "");

    assert_eq!(result.code, 2);
    assert!(
        result.stderr.starts_with("error: ") && result.stderr.contains("Usage: omatalk "),
        "{}",
        result.stderr
    );
    assert_eq!(sys.commands(), Vec::<String>::new());
}

#[test]
fn setup_runs_the_embedded_setup_script() {
    let sys = System::new();
    let elsewhere = TempDir::new("cli");

    let result = run(
        Command::new(common::OMATALK)
            .arg("setup")
            .current_dir(elsewhere.path())
            .envs(sys.env())
            .env("OMATALK_BIN", "/usr/bin/true"),
        "",
    );

    assert_ne!(result.code, 0);
    let downloads = sys.downloads();
    assert_eq!(downloads.len(), 1, "{downloads:?}");
    assert!(
        downloads[0].ends_with(
            " https://github.com/thewh1teagle/kokoro-onnx/releases/download/model-files-v1.0/kokoro-v1.0.onnx"
        ),
        "{downloads:?}"
    );
    assert!(!sys.logged("systemctl"));
}

#[test]
fn setup_rejects_extra_arguments() {
    let sys = System::new();

    let result = run(omatalk(["setup", "now"]).envs(sys.env()), "");

    assert_eq!(result.code, 2);
    assert!(
        result.stderr.starts_with("error: ") && result.stderr.contains("Usage: omatalk "),
        "{}",
        result.stderr
    );
    assert_eq!(sys.commands(), Vec::<String>::new());
}

/// A config whose notify command is the fake, and its notify log.
fn notify_environment(tmp: &Path) -> (Vec<(&'static str, PathBuf)>, PathBuf) {
    let config = tmp.join("config.toml");
    write(&config, format!("notify = [\"{FAKES}/notify\"]\n"));
    let notify_log = tmp.join("notify.log");
    let env = vec![
        ("OMATALK_CONFIG", config),
        ("OMATALK_SOCKET", tmp.join("missing.sock")),
        ("OMATALK_TEST_NOTIFY_LOG", notify_log.clone()),
    ];
    (env, notify_log)
}

#[test]
fn version_prints_the_cargo_version_without_a_daemon() {
    for (flag, expected) in [
        ("version", env!("CARGO_PKG_VERSION").to_owned()),
        (
            "--version",
            format!("omatalk {}", env!("CARGO_PKG_VERSION")),
        ),
    ] {
        let tmp = TempDir::new("cli");

        let result = run(
            omatalk([flag]).env("OMATALK_SOCKET", tmp.path().join("missing.sock")),
            "",
        );

        assert_eq!(result.code, 0, "{flag}: {}", result.stderr);
        assert_eq!(result.stdout.trim(), expected, "{flag}");
        assert_eq!(result.stderr, "", "{flag}");
    }
}

#[test]
fn version_does_not_notify_when_the_daemon_is_down() {
    for flag in ["version", "--version"] {
        let tmp = TempDir::new("cli");
        let (env, notify_log) = notify_environment(tmp.path());

        let result = run(omatalk([flag]).envs(env), "");

        assert_eq!(result.code, 0, "{flag}: {}", result.stderr);
        assert!(!notify_log.exists(), "{flag}");
    }
}

#[test]
fn status_failure_does_not_notify() {
    let tmp = TempDir::new("cli");
    let (env, notify_log) = notify_environment(tmp.path());

    let result = run(omatalk(["status"]).envs(env), "");

    assert_eq!(result.code, 1);
    assert!(
        result.stderr.contains("daemon not running"),
        "{}",
        result.stderr
    );
    assert!(!notify_log.exists());
}

#[test]
fn speak_failure_notifies() {
    let tmp = TempDir::new("cli");
    let (env, notify_log) = notify_environment(tmp.path());

    let result = run(omatalk(["speak"]).envs(env), "");

    assert_eq!(result.code, 1);
    assert!(
        result.stderr.contains("daemon not running"),
        "{}",
        result.stderr
    );
    assert!(read(&notify_log).contains("daemon not running"));
}

struct ConfigEnv {
    tmp: TempDir,
    config: PathBuf,
    env: Vec<(&'static str, PathBuf)>,
}

fn config_environment() -> ConfigEnv {
    let tmp = TempDir::new("cli");
    let models = tmp.path().join("models");
    write_voices_archive(&models.join("voices-v1.0.bin"), &FAKE_VOICES);
    let config = tmp.path().join("config.toml");
    let env = vec![
        ("OMATALK_CONFIG", config.clone()),
        ("OMATALK_MODELS", models),
        ("OMATALK_SOCKET", tmp.path().join("missing.sock")),
    ];
    ConfigEnv { tmp, config, env }
}

impl ConfigEnv {
    fn run(&self, args: &[&str]) -> common::Run {
        run(omatalk(args).envs(self.env.clone()), "")
    }

    fn config(&self, args: &[&str]) -> common::Run {
        run(omatalk(["config"]).args(args).envs(self.env.clone()), "")
    }

    fn written(&self) -> toml_edit::DocumentMut {
        read(&self.config).parse().unwrap()
    }
}

fn sorted_voices() -> Vec<&'static str> {
    let mut voices = FAKE_VOICES.to_vec();
    voices.sort();
    voices
}

#[test]
fn config_voices_lists_full_set_without_a_daemon() {
    let env = config_environment();

    let result = env.config(&["voices", "--json"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    let listed: Vec<String> = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(listed, sorted_voices());
}

#[test]
fn config_voices_plain_lists_one_per_line() {
    let env = config_environment();

    let result = env.config(&["voices"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(result.stdout.lines().collect::<Vec<_>>(), sorted_voices());
}

#[test]
fn a_missing_voices_archive_is_reported_not_called_an_unknown_voice() {
    let env = config_environment();
    std::fs::remove_file(env.tmp.path().join("models/voices-v1.0.bin")).unwrap();

    let listed = env.config(&["voices"]);
    let set = env.config(&["set", "voice", "af_bella"]);
    let spoken = env.run(&["speak", "--voice", "af_bella", "hi"]);

    assert_eq!(listed.code, 1);
    assert!(
        listed.stderr.starts_with("voices-v1.0.bin: "),
        "{}",
        listed.stderr
    );
    for result in [set, spoken] {
        assert_eq!(result.code, 1);
        assert_eq!(result.stderr, listed.stderr);
    }
    assert!(!env.config.exists());
}

#[test]
fn config_get_json_reports_full_effective_config() {
    let env = config_environment();

    let result = env.config(&["get", "--json"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    let cfg: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(cfg["voice"], "af_heart");
    assert_eq!(cfg["speed"].as_f64(), Some(1.0));
    assert_eq!(
        cfg["player"],
        serde_json::json!(["pw-cat", "-p", "--raw", "--format", "s16"])
    );
    assert_eq!(cfg["sink_probe"], serde_json::json!(["pactl"]));
    assert_eq!(cfg["wake_lead_ms"], 650);
    assert_eq!(cfg["unload_after_min"], 0);
}

#[test]
fn readme_config_table_lists_every_key_with_its_default() {
    let env = config_environment();
    let result = env.config(&["get", "--json"]);
    assert_eq!(result.code, 0, "{}", result.stderr);
    let cfg: serde_json::Map<String, serde_json::Value> =
        serde_json::from_str(&result.stdout).unwrap();
    let readme = read(common::repo("README.md"));
    let rows: BTreeMap<&str, &str> = readme
        .lines()
        .skip_while(|line| !line.starts_with("| Key | Default |"))
        .skip(2)
        .take_while(|line| line.starts_with('|'))
        .map(|row| {
            let mut cells = row.split('|').skip(1).map(|c| c.trim().trim_matches('`'));
            (cells.next().unwrap(), cells.next().unwrap())
        })
        .collect();
    assert_eq!(
        rows.keys().collect::<Vec<_>>(),
        cfg.keys().collect::<Vec<_>>(),
        "README Config table keys"
    );
    let squash = |s: &str| s.split_whitespace().collect::<String>();
    for (key, default) in cfg {
        let default = match default.as_f64() {
            Some(n) if default.is_f64() => format!("{n:.1}"),
            _ => default.to_string(),
        };
        assert_eq!(
            squash(rows[key.as_str()]),
            default,
            "README default for {key}"
        );
    }
}

#[test]
fn config_get_plain_reports_key_value_lines() {
    let env = config_environment();

    let result = env.config(&["get"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert!(
        result.stdout.lines().any(|l| l == "voice = af_heart"),
        "{}",
        result.stdout
    );
    assert!(
        result.stdout.lines().any(|l| l == "wake_lead_ms = 650"),
        "{}",
        result.stdout
    );
}

#[test]
fn config_set_voice_accepts_valid_voice_and_persists() {
    let env = config_environment();

    let result = env.config(&["set", "voice", "af_bella"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(env.written()["voice"].as_str(), Some("af_bella"));
}

#[test]
fn config_set_voice_rejects_unknown_voice() {
    let env = config_environment();

    let result = env.config(&["set", "voice", "not_a_real_voice"]);

    assert_eq!(result.code, 1);
    assert!(
        result.stderr.contains("not_a_real_voice"),
        "{}",
        result.stderr
    );
    assert!(!env.config.exists());
}

#[test]
fn config_set_speed_accepts_valid_value() {
    let env = config_environment();

    let result = env.config(&["set", "speed", "1.5"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(env.written()["speed"].as_float(), Some(1.5));
}

#[test]
fn config_set_speed_rejects_out_of_range() {
    for value in ["0.4", "2.1"] {
        let env = config_environment();

        let result = env.config(&["set", "speed", value]);

        assert_eq!(result.code, 1, "{value}");
        assert!(
            result.stderr.contains("0.5") && result.stderr.contains("2.0"),
            "{value}: {}",
            result.stderr
        );
    }
}

#[test]
fn config_set_speed_rejects_non_numeric() {
    let env = config_environment();

    let result = env.config(&["set", "speed", "fast"]);

    assert_eq!(result.code, 1);
    assert!(result.stderr.contains("fast"), "{}", result.stderr);
}

#[test]
fn config_set_pause_media_persists_and_get_reports_it() {
    let env = config_environment();
    for (value, want) in [("false", false), ("true", true)] {
        let result = env.config(&["set", "pause_media", value]);

        assert_eq!(result.code, 0, "{value}: {}", result.stderr);
        assert_eq!(env.written()["pause_media"].as_bool(), Some(want));
        let got = env.config(&["get", "--json"]);
        let cfg: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        assert_eq!(cfg["pause_media"], want);
    }
}

#[test]
fn config_set_pause_media_rejects_anything_but_true_or_false() {
    for value in ["yes", "1", "TRUE", ""] {
        let env = config_environment();

        let result = env.config(&["set", "pause_media", value]);

        assert_eq!(result.code, 1, "{value}");
        assert_eq!(
            result.stderr.trim(),
            format!("{value}: pause_media must be true or false")
        );
        assert!(!env.config.exists());
    }
}

#[test]
fn config_set_wake_lead_persists_as_an_integer_and_get_reports_it() {
    let env = config_environment();
    for ms in [0, 350, 2000] {
        let result = env.config(&["set", "wake_lead_ms", &ms.to_string()]);

        assert_eq!(result.code, 0, "{ms}: {}", result.stderr);
        assert_eq!(env.written()["wake_lead_ms"].as_integer(), Some(ms));
        let got = env.config(&["get", "--json"]);
        let cfg: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        assert_eq!(cfg["wake_lead_ms"], ms);
    }
}

#[test]
fn config_set_wake_lead_rejects_bad_values_with_the_config_wording() {
    for value in ["2001", "600.0", "soon", ""] {
        let env = config_environment();

        let result = env.config(&["set", "wake_lead_ms", value]);

        assert_eq!(result.code, 1, "{value}");
        assert_eq!(
            result.stderr.trim(),
            format!("{value}: wake_lead_ms must be an integer between 0 and 2000")
        );
        assert!(!env.config.exists());
    }
}

#[test]
fn config_set_unload_after_persists_as_an_integer_and_get_reports_it() {
    for min in [0, 5, 60] {
        let env = config_environment();

        let result = env.config(&["set", "unload_after_min", &min.to_string()]);

        assert_eq!(result.code, 0, "{min}: {}", result.stderr);
        assert_eq!(env.written()["unload_after_min"].as_integer(), Some(min));
        let got = env.config(&["get", "--json"]);
        let cfg: serde_json::Value = serde_json::from_str(&got.stdout).unwrap();
        assert_eq!(cfg["unload_after_min"], min);
    }
}

#[test]
fn config_set_with_the_daemon_down_still_succeeds_quietly() {
    let tmp = TempDir::new("cli");
    let (env, notify_log) = notify_environment(tmp.path());

    let result = run(
        omatalk(["config", "set", "unload_after_min", "5"]).envs(env),
        "",
    );

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(result.stdout, "");
    assert_eq!(result.stderr, "");
    assert!(!notify_log.exists(), "a down Daemon must not notify");
    assert!(read(tmp.path().join("config.toml")).contains("unload_after_min = 5"));
}

#[test]
fn config_set_does_not_wait_on_a_daemon_that_never_replies() {
    let tmp = TempDir::new("cli");
    let (mut env, _) = notify_environment(tmp.path());
    let socket = tmp.path().join("silent.sock");
    let listener = std::os::unix::net::UnixListener::bind(&socket).unwrap();
    env.retain(|(key, _)| *key != "OMATALK_SOCKET");
    env.push(("OMATALK_SOCKET", socket));
    // Accepts the reload and holds the connection open without a reply.
    let held = std::thread::spawn(move || listener.accept().map(|(conn, _)| conn));
    let started = std::time::Instant::now();

    let result = run(
        omatalk(["config", "set", "unload_after_min", "5"]).envs(env),
        "",
    );

    assert!(
        started.elapsed() < std::time::Duration::from_secs(3),
        "config set waited {:?}",
        started.elapsed()
    );
    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!((result.stdout.as_str(), result.stderr.as_str()), ("", ""));
    assert!(read(tmp.path().join("config.toml")).contains("unload_after_min = 5"));
    drop(held.join());
}

#[test]
fn config_set_unload_after_rejects_bad_values_with_the_config_wording() {
    for value in ["61", "2.5", "soon", ""] {
        let env = config_environment();

        let result = env.config(&["set", "unload_after_min", value]);

        assert_eq!(result.code, 1, "{value}");
        assert_eq!(
            result.stderr.trim(),
            format!("{value}: unload_after_min must be an integer between 0 and 60")
        );
        assert!(!env.config.exists());
    }
}

#[test]
fn config_set_and_a_bad_config_file_give_the_same_reason() {
    for (key, value, toml) in [
        ("unload_after_min", "61", "61"),
        ("wake_lead_ms", "2001", "2001"),
        ("wake_lead_ms", "600.0", "600.0"),
        ("pause_media", "yes", "\"yes\""),
    ] {
        let env = config_environment();
        let set = env.config(&["set", key, value]);
        write(&env.config, format!("{key} = {toml}\n"));
        let load = env.config(&["get"]);

        assert_eq!((set.code, load.code), (1, 1), "{key} {value}");
        let reason = |stderr: &str| {
            stderr
                .trim()
                .split_once(&format!("{key} must be "))
                .map(|(_, what)| what.to_owned())
        };
        assert!(reason(&set.stderr).is_some(), "{}", set.stderr);
        assert_eq!(reason(&set.stderr), reason(&load.stderr), "{key} {value}");
    }
}

#[test]
fn config_set_keeps_the_file_loadable_for_the_daemon() {
    let env = config_environment();
    write(&env.config, "# mine\nplayer = [\"custom\"]\n");

    let lead = env.config(&["set", "wake_lead_ms", "400"]);
    let pause = env.config(&["set", "pause_media", "false"]);

    assert_eq!(lead.code, 0, "{}", lead.stderr);
    assert_eq!(pause.code, 0, "{}", pause.stderr);

    let text = read(&env.config);
    assert!(
        text.starts_with("# mine\nplayer = [\"custom\"]\n"),
        "{text}"
    );
    let got = env.config(&["get", "--json"]);
    assert_eq!(got.code, 0, "{}", got.stderr);
}

#[test]
fn config_set_rejects_unsettable_key() {
    for key in ["player", "notify", "capture_primary", "lang", "bogus"] {
        let env = config_environment();

        let result = env.config(&["set", key, "whatever"]);

        assert_eq!(result.code, 2, "{key}");
        assert!(
            result.stderr.contains(
                "[possible values: voice, speed, pause_media, wake_lead_ms, unload_after_min]"
            ),
            "{key}: {}",
            result.stderr
        );
    }
}

#[test]
fn speak_voice_rejects_unknown_voice_before_touching_daemon() {
    let env = config_environment();

    let result = env.run(&["speak", "--voice", "not_a_real_voice", "hi"]);

    assert_eq!(result.code, 1);
    assert!(
        result.stderr.contains("not_a_real_voice"),
        "{}",
        result.stderr
    );
    // An invalid --voice is rejected before the socket is touched at all,
    // same as `config set voice <invalid>`.
    assert!(
        !result.stderr.contains("daemon not running"),
        "{}",
        result.stderr
    );
}

#[test]
fn speak_voice_valid_reaches_the_same_daemon_down_failure_as_plain_speak() {
    let env = config_environment();
    write(&env.config, format!("notify = [\"{FAKES}/notify\"]\n"));
    let notify_log = env.tmp.path().join("notify.log");

    let result = run(
        omatalk(["speak", "--voice", "af_bella", "hi"])
            .envs(env.env.clone())
            .env("OMATALK_TEST_NOTIFY_LOG", &notify_log),
        "",
    );

    assert_eq!(result.code, 1);
    assert!(
        result.stderr.contains("daemon not running"),
        "{}",
        result.stderr
    );
    assert!(read(&notify_log).contains("daemon not running"));
}

#[test]
fn speak_daemon_down_survives_missing_notify_binary() {
    let tmp = TempDir::new("cli");
    let config = tmp.path().join("config.toml");
    write(&config, "notify = [\"/no-such-omatalk-notify\"]\n");

    let result = run(
        omatalk(["speak"])
            .env("OMATALK_CONFIG", &config)
            .env("OMATALK_SOCKET", tmp.path().join("missing.sock")),
        "",
    );

    assert_eq!(result.code, 1);
    assert!(
        result.stderr.contains("daemon not running"),
        "{}",
        result.stderr
    );
}

#[test]
fn config_set_round_trip_preserves_untouched_keys() {
    let env = config_environment();
    write(&env.config, "player = [\"custom-player\", \"--flag\"]\n");

    assert_eq!(env.config(&["set", "voice", "af_bella"]).code, 0);
    assert_eq!(env.config(&["set", "speed", "1.5"]).code, 0);

    let result = env.config(&["get", "--json"]);
    let cfg: serde_json::Value = serde_json::from_str(&result.stdout).unwrap();
    assert_eq!(cfg["voice"], "af_bella");
    assert_eq!(cfg["speed"].as_f64(), Some(1.5));
    assert_eq!(
        cfg["player"],
        serde_json::json!(["custom-player", "--flag"])
    );
}

#[test]
fn config_set_keeps_the_file_mode() {
    use std::os::unix::fs::PermissionsExt;
    let env = config_environment();
    write(&env.config, "voice = \"af_heart\"\n");
    common::chmod(&env.config, 0o600);

    let result = env.config(&["set", "speed", "1.5"]);

    assert_eq!(result.code, 0, "{}", result.stderr);
    let mode = std::fs::metadata(&env.config).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(env.written()["speed"].as_float(), Some(1.5));
}

#[test]
fn config_set_writes_through_a_dotfiles_symlink() {
    for live in [true, false] {
        let env = config_environment();
        let target = env.tmp.path().join("dotfiles/omatalk/config.toml");
        if live {
            write(&target, "voice = \"af_heart\"\n");
        }
        std::os::unix::fs::symlink("dotfiles/omatalk/config.toml", &env.config).unwrap();

        let result = env.config(&["set", "speed", "1.5"]);

        assert_eq!(result.code, 0, "live={live}: {}", result.stderr);
        let link = std::fs::symlink_metadata(&env.config).unwrap();
        assert!(link.file_type().is_symlink(), "live={live}");
        let doc: toml_edit::DocumentMut = read(&target).parse().unwrap();
        assert_eq!(doc["speed"].as_float(), Some(1.5), "live={live}");
        assert_eq!(
            doc.get("voice").and_then(|v| v.as_str()),
            live.then_some("af_heart"),
            "live={live}"
        );
    }
}

#[test]
fn help_prints_to_stdout_and_exits_zero() {
    for args in [
        &["--help"][..],
        &["-h"],
        &["help", "render"],
        &["render", "--help"],
    ] {
        let result = run(&mut omatalk(args), "");

        assert_eq!(result.code, 0, "{args:?}: {}", result.stderr);
        assert!(
            result.stdout.contains("Usage: omatalk "),
            "{args:?}: {}",
            result.stdout
        );
        assert_eq!(result.stderr, "", "{args:?}");
    }
}

#[test]
fn no_arguments_prints_help_and_exits_two() {
    let result = run(&mut omatalk(Vec::<&str>::new()), "");

    assert_eq!(result.code, 2);
    assert!(result.stderr.contains("Commands:"), "{}", result.stderr);
}
