use crate::common::{names, read, run, sha256_bytes, write};
use crate::fake::*;

const URL: &str = "https://github.com/zerobearing2/omatalk/releases/download";

/// A machine with a package for `version` (`0.12.3`, `0.12.3-rc.1`) on its
/// release URL. Returns the SHA-256 the stamped install.sh pins.
fn machine(version: &str, pkgver: &str) -> (Fake, String) {
    let fake = Fake::new();
    let sha256 = fake.serve_package(version, pkgver);
    (fake, sha256)
}

fn setup_calls(fake: &Fake) -> usize {
    let calls = fake.path("state/setup-calls");
    if calls.exists() {
        read(calls).lines().count()
    } else {
        0
    }
}

/// Nothing changed: no download, no sudo, no pacman write, no setup, and no
/// package change.
fn assert_untouched(fake: &Fake, installed_before: Option<String>) {
    assert_eq!(
        fake.calls(&["curl", "sudo", "omarchy"]),
        Vec::<String>::new()
    );
    assert_eq!(setup_calls(fake), 0);
    assert_eq!(fake.installed_package(), installed_before);
    assert_eq!(names(fake.path("tmp")), Vec::<String>::new());
}

#[test]
fn a_fresh_install_downloads_checks_installs_then_sets_up() {
    let (fake, sha256) = machine("0.12.3", "0.12.3-1");

    let result = fake.install_stamped("0.12.3", &sha256, "");

    assert_eq!(result.code, 0, "{}", result.stderr);
    let curl = fake.calls(&["curl"]);
    assert_eq!(curl.len(), 1, "{curl:?}");
    for want in [
        "--proto =https --proto-redir =https",
        &format!("-o <tmp>/{PACKAGE} {URL}/v0.12.3/{PACKAGE}"),
    ] {
        assert!(curl[0].contains(want), "{want:?} not in {curl:?}");
    }
    assert!(!curl[0].contains("http,https"), "{curl:?}");
    assert_eq!(
        fake.calls(&["sudo", "omarchy"]),
        [format!("sudo pacman -U <tmp>/{PACKAGE}")]
    );
    assert!(
        result
            .stdout
            .contains(&format!("omatalk-bin 0.12.3-1 (SHA-256 {sha256})")),
        "{}",
        result.stdout
    );
    assert_eq!(fake.installed_package().unwrap(), "omatalk-bin 0.12.3-1");
    assert_eq!(setup_calls(&fake), 1);
    assert_eq!(names(fake.path("tmp")), Vec::<String>::new());
    let log = fake.commands();
    let pacman_u = log.iter().position(|l| l.starts_with("pacman -U")).unwrap();
    assert!(fake.last_index("curl ") < pacman_u, "{log:?}");
}

/// Under `curl | bash` stdin is the drained pipe, so pacman's own prompt reads
/// from the terminal. Without a terminal it must not wait for an answer.
#[test]
fn pacman_prompts_on_the_terminal_and_falls_back_to_noconfirm_without_one() {
    let (mut fake, sha256) = machine("0.12.3", "0.12.3-1");
    write(fake.path("terminal"), "y\n");
    let terminal = fake.path("terminal");
    fake.set("ASK_FROM", terminal);

    let result = fake.install_stamped("0.12.3", &sha256, "");

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(
        fake.calls(&["sudo"]),
        [format!("sudo pacman -U <tmp>/{PACKAGE}")]
    );
    assert_eq!(read(fake.path("state/pacman-stdin")), "y\n");
    assert_eq!(setup_calls(&fake), 1);

    let (mut fake, sha256) = machine("0.12.3", "0.12.3-1");
    let missing = fake.path("no-terminal");
    fake.set("ASK_FROM", missing);

    let result = fake.install_stamped("0.12.3", &sha256, "");

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(
        fake.calls(&["sudo"]),
        [format!("sudo pacman -U --noconfirm <tmp>/{PACKAGE}")]
    );
    assert!(!fake.path("state/pacman-stdin").exists());
    assert_eq!(setup_calls(&fake), 1);
}

#[test]
fn a_bad_hash_changes_nothing_and_runs_no_setup() {
    let (fake, sha256) = machine("0.12.3", "0.12.3-1");
    let bad = format!(
        "{}{}",
        if sha256.starts_with('0') { "1" } else { "0" },
        &sha256[1..]
    );

    let result = fake.install_stamped("0.12.3", &bad, "");

    assert_ne!(result.code, 0);
    assert!(
        result.stdout.contains("nothing was changed"),
        "{}",
        result.stdout
    );
    assert!(result.stdout.contains(&sha256), "{}", result.stdout);
    assert_eq!(fake.calls(&["curl"]).len(), 1);
    assert_eq!(fake.calls(&["sudo", "omarchy"]), Vec::<String>::new());
    assert_eq!(setup_calls(&fake), 0);
    assert_eq!(fake.installed_package(), None);
    assert_eq!(names(fake.path("tmp")), Vec::<String>::new());
}

/// A rerun skips the download and pacman, and still runs setup. Only the
/// pkgver counts: an OPR pkgrel bump is the same release.
#[test]
fn the_installed_version_equal_to_this_release_skips_the_download() {
    for (version, pkgver, installed) in [
        ("0.12.3", "0.12.3-1", "0.12.3-1"),
        ("0.12.3", "0.12.3-1", "0.12.3-2"),
        ("0.12.3-rc.1", "0.12.3rc1-1", "0.12.3rc1-1"),
        ("0.12.3-rc.1", "0.12.3rc1-1", "0.12.3rc1-3"),
    ] {
        let (fake, sha256) = machine(version, pkgver);
        fake.seed_package(installed);

        let result = fake.install_stamped(version, &sha256, "");

        assert_eq!(result.code, 0, "{installed}: {}", result.stderr);
        assert!(
            result
                .stdout
                .contains(&format!("omatalk-bin {installed} is up to date")),
            "{installed}: {}",
            result.stdout
        );
        assert_eq!(
            fake.calls(&["curl", "sudo", "omarchy"]),
            Vec::<String>::new()
        );
        assert_eq!(setup_calls(&fake), 1, "{installed}");
        assert_eq!(
            fake.installed_package().unwrap(),
            format!("omatalk-bin {installed}")
        );
    }
}

/// A dev build, a hotfix or another repo's build sorts above this release.
#[test]
fn a_newer_installed_version_refuses_and_changes_nothing() {
    for (version, pkgver, installed) in [
        ("0.12.3", "0.12.3-1", "0.12.4-1"),
        ("0.12.3", "0.12.3-1", "0.12.4-2"),
        ("0.12.3", "0.12.3-1", "0.12.3.r5.gabcdef0-1"),
        ("0.12.3", "0.12.3-1", "1:0.1.0-1"),
        ("0.12.3-rc.1", "0.12.3rc1-1", "0.12.3-1"),
        ("0.12.3-rc.1", "0.12.3rc1-1", "0.12.3rc2-1"),
    ] {
        let (fake, sha256) = machine(version, pkgver);
        fake.seed_package(installed);

        let result = fake.install_stamped(version, &sha256, "");

        assert_eq!(result.code, 1, "{installed}: {}", result.stderr);
        assert!(
            result
                .stdout
                .contains(&format!("omatalk-bin {installed} is newer"))
                && result.stdout.contains("not downgrading"),
            "{installed}: {}",
            result.stdout
        );
        assert_untouched(&fake, Some(format!("omatalk-bin {installed}")));
    }
}

#[test]
fn an_older_installed_version_is_upgraded() {
    for (version, pkgver, installed) in [
        ("0.12.3", "0.12.3-1", "0.12.2-1"),
        ("0.12.3", "0.12.3-1", "0.12.3rc1-1"),
        ("0.12.3-rc.1", "0.12.3rc1-1", "0.12.2-1"),
        ("0.12.10", "0.12.10-1", "0.12.9-1"),
    ] {
        let (fake, sha256) = machine(version, pkgver);
        fake.seed_package(installed);

        let result = fake.install_stamped(version, &sha256, "");

        assert_eq!(result.code, 0, "{installed}: {}", result.stderr);
        assert_eq!(
            fake.installed_package().unwrap(),
            format!("omatalk-bin {pkgver}"),
            "{installed}"
        );
        assert_eq!(fake.calls(&["sudo"]).len(), 1, "{installed}");
        assert_eq!(setup_calls(&fake), 1, "{installed}");
    }
}

/// Stale sync databases fail the dependency check, and the script must not
/// run `pacman -Sy`, which would be a partial upgrade.
#[test]
fn a_failed_pacman_stops_before_setup_and_points_to_omarchy_update() {
    let (mut fake, sha256) = machine("0.12.3", "0.12.3-1");
    fake.set("FAKE_PACMAN_U_FAIL", "1");

    let result = fake.install_stamped("0.12.3", &sha256, "");

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(
        result.stdout.contains("omarchy update"),
        "{}",
        result.stdout
    );
    assert_eq!(setup_calls(&fake), 0);
    assert_eq!(fake.installed_package(), None);
    assert_eq!(names(fake.path("tmp")), Vec::<String>::new());
    assert!(
        fake.commands().iter().all(|l| !l.contains("-Sy")),
        "{:?}",
        fake.commands()
    );
}

#[test]
fn a_failed_download_changes_nothing() {
    let fake = Fake::new();

    let result = fake.install_stamped("0.12.3", &"0".repeat(64), "");

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(
        result.stdout.contains("nothing was changed"),
        "{}",
        result.stdout
    );
    assert_eq!(fake.calls(&["sudo", "omarchy"]), Vec::<String>::new());
    assert_eq!(setup_calls(&fake), 0);
    assert_eq!(names(fake.path("tmp")), Vec::<String>::new());
}

/// T0's harness serves a local package over plain http from OMATALK_DOWNLOAD_BASE.
#[test]
fn the_download_base_replaces_the_release_url_and_allows_http() {
    let mut fake = Fake::new();
    let body = "omatalk-bin 0.12.3-1\n";
    write(fake.site(&format!("local/{PACKAGE}")), body);
    fake.set("OMATALK_DOWNLOAD_BASE", "http://10.0.2.2:8099/local/");

    let result = fake.install_stamped("0.12.3", &sha256_bytes(body.as_bytes()), "");

    assert_eq!(result.code, 0, "{}", result.stderr);
    let curl = fake.calls(&["curl"]);
    assert_eq!(curl.len(), 1, "{curl:?}");
    for want in [
        "--proto =http,https --proto-redir =http,https",
        &format!("http://10.0.2.2:8099/local/{PACKAGE}"),
    ] {
        assert!(curl[0].contains(want), "{want:?} not in {curl:?}");
    }
    assert!(!curl[0].contains("github.com"), "{curl:?}");
    assert_eq!(fake.installed_package().unwrap(), "omatalk-bin 0.12.3-1");
    assert_eq!(setup_calls(&fake), 1);
}

/// master's copy says 0.0.0-dev: it names no release, so it installs nothing.
#[test]
fn the_unreleased_copy_refuses() {
    let fake = Fake::new();
    fake.serve_package("0.0.0-dev", "0.0.0-dev-1");

    let result = fake.install("");

    assert_eq!(result.code, 1, "{}", result.stderr);
    assert!(result.stdout.contains("unreleased"), "{}", result.stdout);
    assert_untouched(&fake, None);
}

#[test]
fn installer_requires_omarchy() {
    let (mut fake, sha256) = machine("0.12.3", "0.12.3-1");
    fake.seed_curl_install();
    fake.without_omarchy();

    let result = fake.install_stamped("0.12.3", &sha256, "");

    assert_ne!(result.code, 0);
    assert!(
        result.stdout.contains("requires Omarchy"),
        "{}",
        result.stdout
    );
    assert_eq!(fake.commands(), Vec::<String>::new());
    assert!(fake.launcher().is_file());
    assert_eq!(setup_calls(&fake), 0);
}

/// install.sh leaves a curl-era install to `omatalk setup`, which removes it.
#[test]
fn a_curl_era_install_gets_the_package_and_setup() {
    let (fake, sha256) = machine("0.12.3", "0.12.3-1");
    fake.seed_curl_install();

    let result = fake.install_stamped("0.12.3", &sha256, "");

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(fake.installed_package().unwrap(), "omatalk-bin 0.12.3-1");
    assert_eq!(setup_calls(&fake), 1);
    assert_eq!(read(fake.launcher()), launcher_script("curl-era"));
}

/// A download cut off at any byte must run nothing: everything but the pins
/// and function definitions is inside main, called on the last line. The one
/// exception is a cut after `main` itself, which is the whole call.
#[test]
fn every_prefix_of_the_install_script_runs_nothing() {
    let (fake, sha256) = machine("0.12.3", "0.12.3-1");
    let script = fake.stamped_install("0.12.3", &sha256);
    let text = read(&script);
    let call = text.rfind("main \"$@\"").unwrap();
    assert_eq!(&text[call..], "main \"$@\"\n");
    // Four shells share the prefixes, to keep the run short.
    let driver = r#"
script="$(cat "$1")"
for first in 0 1 2 3; do
  (
    n=$first
    while [ "$n" -lt "$2" ]; do
      bash -c "${script:0:$n}" < /dev/null > /dev/null 2>&1
      n=$((n + 4))
    done
  ) &
done
wait
"#;
    let prefixes = call + "main".len();

    let result = run(
        fake.command("bash")
            .args(["-c", driver, "driver"])
            .arg(&script)
            .arg(prefixes.to_string()),
        "",
    );

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(fake.commands(), Vec::<String>::new());
    assert_eq!(setup_calls(&fake), 0);

    // The check can see a run: a cut after `main` is the complete call.
    let result = run(
        fake.command("bash")
            .args(["-c", driver, "driver"])
            .arg(&script)
            .arg((prefixes + 1).to_string()),
        "",
    );
    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(fake.calls(&["curl"]).len(), 1);
    assert_eq!(setup_calls(&fake), 1);
}
