//! scripts/build.sh --pack-only and the systemd unit.

mod common;

use std::os::unix::net::UnixListener;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{Duration, UNIX_EPOCH};

use common::{System, TempDir, chmod, copy_plugin, read, read_tar_gz, repo, run, sha256, write};

const TARBALL: &str = "omatalk-x86_64.tar.gz";
const FAKE_BINARY: &[u8] = b"\x7fELF fake omatalk binary";
/// A dependency table's column-0 `version` on either side of the package's.
const MANIFEST: &str = "[dependencies.early]\nversion = \"1.0.0\"\n\n\
                        [package]\nname = \"omatalk\"\nversion = \"9.8.7\"\n\n\
                        [dependencies.late]\nversion = \"2.0.0\"\n";

/// The files build.sh reads, copied so packing never touches this tree.
fn checkout(tmp: &Path) -> PathBuf {
    let tree = tmp.join("tree");
    for name in [
        "scripts/build.sh",
        "scripts/lib.sh",
        "systemd/omatalk.service",
        "LICENSE",
    ] {
        let dest = tree.join(name);
        write(&dest, std::fs::read(repo(name)).unwrap());
        let modified = std::fs::metadata(repo(name)).unwrap().modified().unwrap();
        std::fs::File::options()
            .write(true)
            .open(&dest)
            .unwrap()
            .set_modified(modified)
            .unwrap();
    }
    copy_plugin(&tree);
    write(tree.join("Cargo.toml"), MANIFEST);
    let binary = tmp.join("target/release/omatalk");
    write(&binary, FAKE_BINARY);
    chmod(&binary, 0o700);
    tree
}

fn pack(tree: &Path) -> String {
    let result = run(
        Command::new("bash")
            .arg(tree.join("scripts/build.sh"))
            .arg("--pack-only")
            .current_dir(tree)
            .env("CARGO_TARGET_DIR", tree.parent().unwrap().join("target")),
        "",
    );
    assert_eq!(result.code, 0, "{}", result.stderr);
    let digest = sha256(tree.join(TARBALL));
    assert_eq!(result.stdout, format!("packed v9.8.7 {digest}\n"));
    assert_eq!(
        read(tree.join(format!("{TARBALL}.sha256"))),
        format!("{digest}  {TARBALL}\n")
    );
    digest
}

#[test]
fn pack_is_byte_identical_across_runs() {
    let tmp = TempDir::new("pack");
    let tree = checkout(tmp.path());

    let first = pack(&tree);
    std::fs::File::options()
        .write(true)
        .open(tree.join("systemd/omatalk.service"))
        .unwrap()
        .set_modified(UNIX_EPOCH + Duration::from_secs(1))
        .unwrap();
    let second = pack(&tree);

    assert_eq!(first, second);
}

const PLUGIN: &str = "omatalk/omarchy-plugin/zerobearing.omatalk";

#[test]
fn tarball_holds_the_binary_the_unit_the_license_and_the_plugin() {
    let tmp = TempDir::new("pack");
    let tree = checkout(tmp.path());
    pack(&tree);

    let members = read_tar_gz(tree.join(TARBALL));
    let mut names: Vec<&str> = members
        .iter()
        .filter(|m| m.kind != b'5')
        .map(|m| m.name.as_str())
        .collect();
    names.sort();
    assert_eq!(
        names,
        [
            "omatalk/LICENSE",
            "omatalk/omarchy-plugin/zerobearing.omatalk/BarWidget.qml",
            "omatalk/omarchy-plugin/zerobearing.omatalk/LICENSE",
            "omatalk/omarchy-plugin/zerobearing.omatalk/Panel.qml",
            "omatalk/omarchy-plugin/zerobearing.omatalk/manifest.json",
            "omatalk/omatalk",
            "omatalk/omatalk.service",
        ]
    );
    for member in &members {
        assert!(
            member.kind == b'0' || member.kind == 0 || member.kind == b'5',
            "{} is not a file or a directory",
            member.name
        );
        assert_eq!(
            (member.uid, member.gid, member.mtime),
            (0, 0, 0),
            "{}",
            member.name
        );
        if member.kind == b'5' {
            assert_eq!(member.mode, 0o755, "{}", member.name);
        }
    }
    let member = |name: &str| members.iter().find(|m| m.name == name).unwrap();
    assert_eq!(member("omatalk/omatalk").mode, 0o755);
    assert_eq!(member("omatalk/omatalk.service").mode, 0o644);
    assert_eq!(member("omatalk/omatalk").data, FAKE_BINARY);
    assert_eq!(
        member("omatalk/omatalk.service").data,
        std::fs::read(repo("systemd/omatalk.service")).unwrap()
    );
    for file in ["BarWidget.qml", "Panel.qml", "LICENSE"] {
        let packed = member(&format!("{PLUGIN}/{file}"));
        assert_eq!(packed.mode, 0o644, "{file}");
        assert_eq!(
            packed.data,
            std::fs::read(repo(&format!("plugin/zerobearing.omatalk/{file}"))).unwrap(),
            "{file}"
        );
    }
}

#[test]
fn packed_plugin_manifest_carries_the_release_version_and_nothing_else_changes() {
    let tmp = TempDir::new("pack");
    let tree = checkout(tmp.path());
    pack(&tree);

    let members = read_tar_gz(tree.join(TARBALL));
    let manifest = members
        .iter()
        .find(|m| m.name == format!("{PLUGIN}/manifest.json"))
        .unwrap();
    let packed = String::from_utf8(manifest.data.clone()).unwrap();
    let source = read(repo("plugin/zerobearing.omatalk/manifest.json"));

    assert!(source.contains("\"version\": \"0.0.0-dev\""), "{source}");
    assert!(packed.contains("\"version\": \"9.8.7\""), "{packed}");
    assert_eq!(
        packed,
        source.replace("\"version\": \"0.0.0-dev\"", "\"version\": \"9.8.7\"")
    );
}

#[test]
fn unit_runs_the_packaged_binary_as_the_daemon() {
    let unit = read(repo("systemd/omatalk.service"));
    let lines: Vec<&str> = unit.lines().collect();

    for want in [
        "ExecStart=/usr/bin/omatalk daemon",
        "Environment=OMATALK_MODELS=%h/.local/share/omatalk/models",
        "Restart=always",
        "RestartSec=500ms",
        "RuntimeDirectory=omatalk",
        "WantedBy=graphical-session.target",
    ] {
        assert!(lines.contains(&want), "missing {want:?}");
    }
}

fn hook(name: &str) -> Vec<(String, String)> {
    read(repo(&format!("packaging/omatalk-bin/{name}")))
        .lines()
        .filter_map(|line| line.split_once(" = "))
        .map(|(k, v)| (k.to_owned(), v.to_owned()))
        .collect()
}

fn hook_has(hook: &[(String, String)], key: &str, value: &str) -> bool {
    hook.iter().any(|(k, v)| k == key && v == value)
}

#[test]
fn remove_hook_runs_before_removal_and_aborts_on_failure() {
    let text = read(repo("packaging/omatalk-bin/remove-user-services.hook"));
    let hook = hook("remove-user-services.hook");

    assert!(hook_has(&hook, "Operation", "Remove"));
    assert!(hook_has(&hook, "Target", "omatalk-bin"));
    assert!(hook_has(&hook, "When", "PreTransaction"));
    assert!(hook_has(
        &hook,
        "Exec",
        "/usr/lib/omatalk/package-remove omatalk"
    ));
    assert!(text.lines().any(|l| l == "AbortOnFail"));
}

#[test]
fn restart_hook_runs_after_an_upgrade_and_never_fails_the_update() {
    let text = read(repo("packaging/omatalk-bin/restart-user-services.hook"));
    let hook = hook("restart-user-services.hook");

    assert!(hook_has(&hook, "Operation", "Upgrade"));
    assert!(hook_has(&hook, "Target", "omatalk-bin"));
    assert!(hook_has(&hook, "When", "PostTransaction"));
    assert!(hook_has(
        &hook,
        "Exec",
        "/usr/lib/omatalk/package-restart omatalk"
    ));
    assert!(!text.contains("AbortOnFail"));
}

/// alpm runs hooks in filename order, and try-restart must see the new unit
/// that systemd's user daemon-reload hook loads.
#[test]
fn restart_hook_is_installed_to_run_after_the_user_daemon_reload() {
    let pkgbuild = read(repo("packaging/omatalk-bin/PKGBUILD"));
    let installed = pkgbuild
        .split_whitespace()
        .find_map(|word| {
            let word = word.trim_matches('"');
            let name = word.strip_prefix("${pkgdir}/usr/share/libalpm/hooks/")?;
            name.ends_with("-restart-user-services.hook")
                .then_some(name)
        })
        .expect("PKGBUILD installs the restart hook");

    assert!(
        installed > "30-systemd-daemon-reload-user.hook",
        "{installed}"
    );
}

fn package_remove_user(app: &str, tmp: &Path) -> common::Run {
    run(
        Command::new("bash")
            .arg(repo("packaging/omatalk-bin/package-remove"))
            .args(["--user", app])
            .arg(tmp.join("home"))
            .arg(tmp.join("runtime")),
        "",
    )
}

#[test]
fn package_remove_accepts_omatalk_and_drops_only_its_enablement_link() {
    let tmp = TempDir::new("hook");
    let wants = tmp
        .path()
        .join("home/.config/systemd/user/graphical-session.target.wants");
    std::fs::create_dir_all(&wants).unwrap();
    for unit in ["omatalk", "other"] {
        std::os::unix::fs::symlink(
            format!("/usr/lib/systemd/user/{unit}.service"),
            wants.join(format!("{unit}.service")),
        )
        .unwrap();
    }

    let result = package_remove_user("omatalk", tmp.path());

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert!(!wants.join("omatalk.service").is_symlink());
    assert!(wants.join("other.service").is_symlink());
}

#[test]
fn package_remove_and_restart_refuse_every_other_app() {
    let tmp = TempDir::new("hook");
    for app in ["omaspeak", "omawake", ""] {
        assert_eq!(package_remove_user(app, tmp.path()).code, 2, "{app:?}");
        for script in ["package-remove", "package-restart"] {
            let result = run(
                Command::new("bash")
                    .arg(repo(&format!("packaging/omatalk-bin/{script}")))
                    .arg(app),
                "",
            );
            assert_eq!(result.code, 2, "{script} {app:?}");
        }
    }
}

fn plugin_link(tmp: &Path) -> PathBuf {
    let plugins = tmp.join("home/.config/omarchy/plugins");
    std::fs::create_dir_all(&plugins).unwrap();
    plugins.join("zerobearing.omatalk")
}

#[test]
fn package_remove_deletes_the_plugin_link_into_usr_share_omatalk() {
    let tmp = TempDir::new("hook");
    let link = plugin_link(tmp.path());
    std::os::unix::fs::symlink(
        "/usr/share/omatalk/omarchy-plugin/zerobearing.omatalk",
        &link,
    )
    .unwrap();

    let result = package_remove_user("omatalk", tmp.path());

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert!(!link.is_symlink());
}

#[test]
fn package_remove_leaves_a_plugin_that_is_not_a_link_into_usr_share_omatalk() {
    let tmp = TempDir::new("hook");
    let link = plugin_link(tmp.path());
    let clone = tmp.path().join("clone");
    write(clone.join("manifest.json"), "{}\n");

    std::fs::create_dir_all(link.join(".git")).unwrap();
    let result = package_remove_user("omatalk", tmp.path());
    assert_eq!(result.code, 0, "{}", result.stderr);
    assert!(link.join(".git").is_dir(), "a git checkout was removed");
    std::fs::remove_dir_all(&link).unwrap();

    for target in [clone.to_str().unwrap(), "/usr/share/omatalk-other/plugin"] {
        std::os::unix::fs::symlink(target, &link).unwrap();
        let result = package_remove_user("omatalk", tmp.path());
        assert_eq!(result.code, 0, "{}", result.stderr);
        assert!(link.is_symlink(), "a link to {target} was removed");
        std::fs::remove_file(&link).unwrap();
    }
    assert!(clone.join("manifest.json").is_file());
}

/// What a user's `zerobearing.omatalk` plugin entry is.
#[derive(Clone, Copy, Debug)]
enum Plugin {
    /// The link `omatalk setup` makes, into /usr/share/omatalk/.
    Packaged,
    LinkElsewhere,
    Directory,
    Missing,
}

/// One logged-in user, alice, for the hooks. Every command they run is a stub
/// from tests/fakes/system, so neither the real shell nor the real user manager
/// is in reach.
struct Hook {
    sys: System,
}

impl Hook {
    fn new() -> Hook {
        let mut sys = System::new();
        sys.isolated_path(&["env", "readlink", "rm", "touch"]);
        let runtime = sys.path("runtime");
        std::fs::create_dir_all(&runtime).unwrap();
        UnixListener::bind(runtime.join("bus")).unwrap();
        // package-restart finds a user's manager under /run/user/<uid>, so the
        // uid climbs out of /run/user to this runtime directory.
        assert!(
            Path::new("/run/user").is_dir(),
            "/run/user is missing: the fake passwd uid ../..<runtime> needs it to resolve"
        );
        sys.set(
            "FAKE_PASSWD",
            format!(
                "alice:x:../..{}:1000::{}:/bin/bash",
                runtime.display(),
                sys.path("home").display()
            ),
        );
        // The test runner's OMARCHY_PATH is set, and root's hooks never see one.
        sys.set("OMARCHY_PATH", "/inherited/omarchy");
        Hook { sys }
    }

    fn manager_env(&mut self, env: &str) {
        self.sys.set("FAKE_MANAGER_ENV", env);
    }

    fn plugin(&self, config: &Path, plugin: Plugin) {
        let entry = config.join("omarchy/plugins/zerobearing.omatalk");
        std::fs::create_dir_all(entry.parent().unwrap()).unwrap();
        let target = match plugin {
            Plugin::Packaged => "/usr/share/omatalk/omarchy-plugin/zerobearing.omatalk",
            Plugin::LinkElsewhere => "/usr/share/omatalk-other/zerobearing.omatalk",
            Plugin::Directory => {
                std::fs::create_dir(&entry).unwrap();
                return;
            }
            Plugin::Missing => return,
        };
        std::os::unix::fs::symlink(target, &entry).unwrap();
    }

    fn home_config(&self) -> PathBuf {
        self.sys.path("home/.config")
    }

    fn restart(&self) -> common::Run {
        let mut cmd = self.sys.command("/bin/bash");
        cmd.arg(repo("packaging/omatalk-bin/package-restart"))
            .arg("omatalk");
        run(&mut cmd, "")
    }

    fn remove(&self) -> common::Run {
        let mut cmd = self.sys.command("/bin/bash");
        cmd.arg(repo("packaging/omatalk-bin/package-remove"))
            .args(["--user", "omatalk"])
            .arg(self.sys.path("home"))
            .arg(self.sys.path("runtime"));
        run(&mut cmd, "")
    }
}

const TRY_RESTART: &str = "systemctl --user try-restart omatalk.service";
const RESTART_SHELL: &str = "omarchy-restart-shell";

#[test]
fn package_restart_restarts_the_daemon_then_the_shell_for_a_plugin_link_into_usr_share_omatalk() {
    let mut hook = Hook::new();
    hook.manager_env("OMARCHY_PATH=/home/alice/omarchy");
    hook.plugin(&hook.home_config(), Plugin::Packaged);

    let result = hook.restart();

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(result.stderr, "");
    let log = hook.sys.commands();
    let daemon = log.iter().position(|l| l == TRY_RESTART);
    let shell = log
        .iter()
        .position(|l| l == "omarchy-restart-shell OMARCHY_PATH=/home/alice/omarchy");
    assert!(daemon.is_some() && shell > daemon, "{log:?}");
    assert_eq!(log.iter().filter(|l| *l == "runuser alice").count(), 1);
    assert_eq!(result.stdout, ":: Restarting the Omarchy shell for alice\n");
}

#[test]
fn package_restart_leaves_the_shell_alone_without_a_plugin_link_into_usr_share_omatalk() {
    for plugin in [Plugin::Missing, Plugin::LinkElsewhere, Plugin::Directory] {
        let hook = Hook::new();
        hook.plugin(&hook.home_config(), plugin);

        let result = hook.restart();

        assert_eq!(result.code, 0, "{plugin:?}: {}", result.stderr);
        assert_eq!(result.stderr, "", "{plugin:?}");
        assert!(hook.sys.logged_line(TRY_RESTART), "{plugin:?}");
        assert!(!hook.sys.logged(RESTART_SHELL), "{plugin:?}");
    }
}

#[test]
fn package_restart_reads_the_plugin_link_under_an_absolute_xdg_config_home_only() {
    let mut hook = Hook::new();
    let config = hook.sys.path("config");
    hook.manager_env(&format!("XDG_CONFIG_HOME={}", config.display()));
    hook.plugin(&config, Plugin::Packaged);
    assert_eq!(hook.restart().code, 0);
    assert!(hook.sys.logged(RESTART_SHELL));

    let mut hook = Hook::new();
    hook.manager_env("XDG_CONFIG_HOME=config");
    hook.plugin(&hook.home_config(), Plugin::Packaged);
    assert_eq!(hook.restart().code, 0);
    assert!(hook.sys.logged(RESTART_SHELL));
}

#[test]
fn package_restart_skips_the_shell_and_says_so_when_xdg_config_home_is_quoted() {
    let mut hook = Hook::new();
    hook.manager_env(r"XDG_CONFIG_HOME=$'/home/alice/my\'config'");
    hook.plugin(&hook.home_config(), Plugin::Packaged);

    let result = hook.restart();

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(
        result.stderr,
        ":: Could not tell where alice's config is; run: omarchy restart shell\n"
    );
    assert!(hook.sys.logged_line(TRY_RESTART));
    assert!(!hook.sys.logged(RESTART_SHELL));
}

#[test]
fn package_restart_still_restarts_the_shell_when_the_daemon_restart_fails() {
    let mut hook = Hook::new();
    hook.plugin(&hook.home_config(), Plugin::Packaged);
    hook.sys.set("FAKE_TRY_RESTART_STATUS", "1");

    let result = hook.restart();

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(
        result.stderr,
        ":: Could not restart omatalk.service for alice; restart it with: systemctl --user restart omatalk.service\n"
    );
    assert!(hook.sys.logged(RESTART_SHELL));
}

#[test]
fn package_restart_user_mode_refuses_an_app_it_does_not_manage() {
    let hook = Hook::new();
    let mut cmd = hook.sys.command("/bin/bash");
    cmd.arg(repo("packaging/omatalk-bin/package-restart"))
        .args(["--user", "other", "alice"]);

    let result = run(&mut cmd, "");

    assert_eq!(result.code, 2);
    assert!(hook.sys.commands().is_empty());
}

#[test]
fn package_restart_starts_no_shell_for_a_user_whose_shell_does_not_answer() {
    let mut hook = Hook::new();
    hook.plugin(&hook.home_config(), Plugin::Packaged);
    hook.sys
        .set("FAKE_SHELL_ERROR", "omarchy-shell is not running");

    let result = hook.restart();

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(result.stderr, "");
    assert!(hook.sys.logged_line(TRY_RESTART));
    assert!(!hook.sys.logged(RESTART_SHELL));
}

#[test]
fn package_restart_skips_the_shell_without_omarchy_restart_shell() {
    let hook = Hook::new();
    hook.plugin(&hook.home_config(), Plugin::Packaged);
    std::fs::remove_file(hook.sys.path("bin/omarchy-restart-shell")).unwrap();

    let result = hook.restart();

    assert_eq!(result.code, 0, "{}", result.stderr);
    assert_eq!(result.stderr, "");
    assert!(hook.sys.logged_line(TRY_RESTART));
    assert!(!hook.sys.logged("omarchy-shell"));
}

#[test]
fn package_restart_names_the_manual_restart_when_the_shell_restart_fails() {
    let mut hook = Hook::new();
    hook.plugin(&hook.home_config(), Plugin::Packaged);
    hook.sys.set("FAKE_RESTART_SHELL_STATUS", "1");

    let result = hook.restart();

    assert_eq!(result.code, 0);
    assert_eq!(
        result.stderr,
        ":: Could not restart the Omarchy shell for alice; run: omarchy restart shell\n"
    );
    assert!(hook.sys.logged(RESTART_SHELL));
}

#[test]
fn hooks_take_a_plain_absolute_omarchy_path_from_the_manager_else_usr_share_omarchy() {
    const DEFAULT: &str = "/usr/share/omarchy";
    for (manager_env, omarchy_path) in [
        ("OMARCHY_PATH=/home/alice/omarchy", "/home/alice/omarchy"),
        ("HOME=/home/alice", DEFAULT),
        ("OMARCHY_PATH=omarchy", DEFAULT),
        ("OMARCHY_PATH=", DEFAULT),
        (r"OMARCHY_PATH=$'/home/alice/oma rchy'", DEFAULT),
    ] {
        let mut hook = Hook::new();
        hook.manager_env(manager_env);
        hook.plugin(&hook.home_config(), Plugin::Packaged);
        assert_eq!(hook.restart().code, 0, "{manager_env}");
        for line in [
            format!("omarchy-shell shell ping OMARCHY_PATH={omarchy_path}"),
            format!("omarchy-restart-shell OMARCHY_PATH={omarchy_path}"),
        ] {
            assert!(hook.sys.logged_line(&line), "{manager_env}: {line}");
        }

        let mut hook = Hook::new();
        hook.manager_env(manager_env);
        let result = hook.remove();
        assert_eq!(result.code, 0, "{manager_env}: {}", result.stderr);
        let rescan = format!("omarchy-shell -q shell rescanPlugins OMARCHY_PATH={omarchy_path}");
        assert!(hook.sys.logged_line(&rescan), "{manager_env}: {rescan}");
    }
}
