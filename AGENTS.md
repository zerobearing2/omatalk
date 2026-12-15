# Omatalk

Local text-to-speech for Omarchy: a hotkey makes the machine speak your
selected text. Use the terms in `GLOSSARY.md`. The package
`omatalk-bin` is the only install. Until OPR carries it, it installs from GitHub
Releases (`docs/adr/0010-until-opr-the-package-installs-from-github-releases.md`).

## Repository map

- `src/` is one Rust crate and one binary. `omatalk daemon` is the Daemon, and
  every other argv is the CLI.
- `src/protocol.rs` is the only module that spells socket words. Keep `follow`
  and the state words `idle`, `speaking`, and `error` unchanged, because plugin
  v1.2.2 depends on them.
- `public/` is the site. See [Site](#site).
- `tools/parity/` holds standalone uv scripts, outside the test suite, that
  regenerate reference data from Python spaCy and misaki. Run one directly:
  `tools/parity/dump_misaki.py lines.txt out.jsonl`. See `data/NOTICE.md`.
- `plugin/zerobearing.omatalk/` is the bar plugin: QML, its tests, and its
  README. The package installs it at
  `/usr/share/omatalk/omarchy-plugin/zerobearing.omatalk/`. See
  [Bar plugin](#bar-plugin).
- `setup.sh` is the per-user work the package cannot do: models, unit enable,
  F8 binding, bar plugin link, welcome speech. `omatalk setup` execs the copy
  embedded in the binary. The model pins live in `setup.sh`. There is no
  `omatalk uninstall`: `omarchy pkg drop omatalk-bin` removes it, and the
  user's models, config, and F8 line stay, as with any package.
- `install.sh` installs the package from GitHub Releases. `scripts/release.sh`
  stamps `VERSION` and `PKG_SHA256` into the copy it uploads, and the copy on
  master refuses to run. It downloads its own release's `omatalk-bin` package,
  checks the SHA-256 stamped into it, runs `sudo pacman -U`, and execs
  `omatalk setup`. It refuses to downgrade an installed newer package, and
  skips the download when the installed version is already the release's. `OMATALK_DOWNLOAD_BASE` points it at another folder of
  assets (plain http allowed only there), and `ASK_FROM` sets where pacman's
  prompt reads its answers. Setup deletes the curl-era binary and unit, so a
  curl install migrates too. `public/install.sh` dispatches to the latest
  release's copy. When OPR carries the package, `install.sh` goes back to
  `omarchy pkg add`. Retire both at 1.0.
- `packaging/omatalk-bin/` is a PKGBUILD and the two alpm hooks with their
  scripts (`package-remove`, `package-restart`). The recipe in
  omacom/omarchy-pkgs carries the same hooks. A hook change lands in both,
  with `tests/pack.rs` here and `tests/omatalk-package-hooks.py` there.
  `package-remove` also deletes each user's plugin link, but only a link into
  `/usr/share/omatalk/`. After an upgrade, `package-restart` restarts the
  Omarchy shell for each user whose running shell answers and whose plugin
  link points into `/usr/share/omatalk/`, because the shell's watcher does not
  follow the link and its `reloadPlugins` keeps the old QML. It makes one
  `runuser` call per account, as `package-remove` does, and the hook's
  `Description` says it restarts the shell, so omacom/omarchy-pkgs needs that
  line too. The hooks run as root, which has no `OMARCHY_PATH`, so they take a
  plain absolute one from the user's manager environment, else
  `/usr/share/omarchy`. A quoted `XDG_CONFIG_HOME` is not guessed at: the
  restart is skipped with a warning. `build_package` in
  `scripts/lib.sh` stages `packaging/omatalk-bin/` and runs `makepkg` for both
  `scripts/dev-install.sh` and `scripts/release.sh`, on the `makepkg.conf` and
  stand-in `pacman` in `packaging/build/`, so a package
  carries no builder's packager or installed-package list.
- `scripts/dev-install.sh` dogfoods this checkout: it builds `packaging/omatalk-bin` as
  `omatalk-bin` at `<newest tag>.r<commits>.g<sha>` and runs
  `sudo pacman -U` on it. On a new machine, run `omatalk setup` afterwards.
  `omarchy pkg drop omatalk-bin`, then the install one-liner, goes back.
- `scripts/build.sh` runs from `scripts/release.sh`. Keep both build scripts
  out of the Makefile.
- `tools/vm/` is the install test harness on Omarchy's prebuilt VM image.
  `tools/vm/fetch` downloads the image to `~/Claude/omatalk-vm/`.
  `tools/vm/run <scenario>` boots a fresh guest, runs `tools/vm/scenarios/<scenario>`
  over SSH, and prints a log directory. `tools/vm/serve <dir>` serves local
  assets to the guest at `10.0.2.2`. Each scenario's header lists the `GUEST_*`
  variables it reads.

## Bar plugin

The bar plugin lives in `plugin/zerobearing.omatalk/`, so it ships in the
package and always matches the Daemon. It came from
https://github.com/zerobearing2/omarchy-omatalk-plugin (v1.2.2) with its history.
That repo is archived after the first stable package release.

The plugin calls `/usr/bin/omatalk` only, and the package that ships it always
installs that binary, so it has no not-installed mode. Its `manifest.json` stays at version `0.0.0-dev`, and `scripts/build.sh` and
`scripts/dev-install.sh` stamp the package's version into the packaged copy.
Only `manifest.json`, `BarWidget.qml`, `Panel.qml`, and `LICENSE` are
packaged (`PLUGIN_FILES` in `scripts/lib.sh`).

`omatalk setup` links `~/.config/omarchy/plugins/zerobearing.omatalk` to the
packaged directory, rescans, and enables it. A curl-era git checkout there is
deleted first, then the shell restarts, because a rescan does not reconnect a
replaced widget. Edit the QML in place, then
`ln -sfn $PWD/plugin/zerobearing.omatalk ~/.config/omarchy/plugins/zerobearing.omatalk`
and `omarchy restart shell` to try a change before packaging. `reloadPlugins`
keeps the QML the shell has loaded, so a restart is the reliable way to load an
edit.

Write theme colors as `Commons.Color`, with `import qs.Commons as Commons`
beside `import qs.Commons`, as the Omarchy shell does. Qt 6.12's QtQuick has its
own `Color` singleton, and in `qmltestrunner` a bare `Color` resolves to it.

## Release

`master` is the dev line, and pushing to it publishes nothing. A release is a
tag plus its GitHub Release (`docs/adr/0007-releases-are-tags-from-master.md`).

```sh
make rc VERSION=0.10.0        # v0.10.0-rc.N, a GitHub prerelease
make release VERSION=0.10.0   # v0.10.0; an RC first is optional
```

Both run `scripts/release.sh`. It requires branch `master` or `release-X.Y.x`,
`VERSION` as `x.y.z` (`X.Y.z` on a release branch), a clean tree, and HEAD equal
to `origin/<branch>`. An RC is optional: `make release` tags HEAD whether or
not an RC came first.

The script builds in a temporary worktree. It sets the version, runs
`cargo test --locked`, `make lint`, and `scripts/build.sh`, then builds the
`omatalk-bin` package from that binary and stamps its version and SHA-256 into
`install.sh`. It commits `Release vTAG`, tags the commit, pushes only the tag,
and runs `gh release create --verify-tag`. A release commit never goes on a branch.

Keep master's `Cargo.toml` version at `0.0.0-dev`, so a local build never claims
to be a release. The release commit pins only `Cargo.toml`, `Cargo.lock`, and
`install.sh`'s `VERSION` and `PKG_SHA256`, and master's `install.sh` keeps
`0.0.0-dev` and `unstamped`. The tarball is the source of the `omatalk-bin`
recipe in omacom/omarchy-pkgs, whose `pkgver` and tarball checksum change per
release.

Until OPR merges `omatalk-bin` (omacom/omarchy-pkgs#3271), a release reaches
users as its own package asset: `omatalk-bin-x86_64.pkg.tar.zst` with its
`.sha256`, built by `scripts/release.sh`. `install.sh` downloads it and runs
`sudo pacman -U` on the file. A remote-URL `pacman -U` fails under the default
`SigLevel`, which wants a `.sig`, and releases are not signed. The one-liner on
the site and README reaches the latest release through `releases/latest`, so a
release that does not take it, an RC or an old line's hotfix, reaches no one
through it (`docs/adr/0010-until-opr-the-package-installs-from-github-releases.md`).

Once OPR merges, a version bump needs no PR to omarchy-pkgs. OPR's
`sync-upstream.yml` reads the recipe's GitHub Releases watch every 6 hours.
When it sees a stable tag newer than `pkgver`, it opens
`auto/sync-upstream-omatalk-bin`, which merges and publishes itself once its
build is green. Then `omarchy update` carries each release to users within
hours, with no review. The watch skips prereleases, so an RC ships nothing.

The release's package and OPR's must sort the same, so `omarchy update` takes
over cleanly: the same `pkgver`, `pkgrel=1`, and never an `epoch`. pacman
replaces an installed package with a repository's only when the repository's
version is strictly newer.

A packaging change does need a PR to omarchy-pkgs: edit
`pkgbuilds/omatalk-bin/` and bump `pkgrel`, or make the edit in the next
version's sync PR. That covers the hooks and their scripts, `depends`, and
the PKGBUILD itself. The copies in `packaging/omatalk-bin/` never reach OPR on their
own.

To test an RC, point a local `omatalk-bin` recipe at the RC's tarball, build it
with `makepkg`, and install it with `sudo pacman -U`. `scripts/dev-install.sh`
does the same for this checkout.

`releases/latest` feeds the site's install.sh dispatcher, which old binaries'
`omatalk upgrade` also read. Only `scripts/release.sh` sets it, and it verifies
the result. RCs never take it. A
stable release takes it only when its version is numerically higher than the
current latest. If the script cannot read it (anything but a 404), it refuses
before it pushes.

The release assets are the tarball `omatalk-x86_64.tar.gz`, the package
`omatalk-bin-x86_64.pkg.tar.zst`, a `.sha256` for each, and the stamped
`install.sh`. The release binary builds in an empty target dir with the
builder's home, cargo, and worktree paths remapped, so neither asset names the
build machine. The package's pkgver is the version, with an RC's `-rc.N` as
`rcN`. `install.sh` as uploaded names that version and pins the package's
SHA-256, so it installs its own release and no other. The tarball holds the
`omatalk` binary, `omatalk.service`, `LICENSE`, and `omarchy-plugin/zerobearing.omatalk/` with the
release version stamped into its manifest. The binary dlopens `onnxruntime-cpu` and
`espeak-ng` only in `omatalk daemon` and `omatalk render`. The package depends
on both.

### Hotfix an old version

Use a `release-X.Y.x` branch, so unreleased master code stays out.

1. Create it once from the tag:
   `git switch -c release-0.9.x v0.9.0 && git push -u origin release-0.9.x`.
2. Land the fix on master, cherry-pick it onto the branch, and push the branch.
   If the cherry-pick is too hard, fix on the branch and port to master at once.
3. On the branch, run `make rc VERSION=0.9.1`, then `make release VERSION=0.9.1`.

A hotfix of an old line does not take `releases/latest`, so the site and its
install.sh dispatcher keep serving the newest line, and the one-liner never
reaches the hotfix. Its install command is the per-tag form:

```sh
bash -c "$(curl -fsSL https://github.com/zerobearing2/omatalk/releases/download/vX.Y.Z/install.sh)"
```

### Plugin release

There is none. A plugin change releases with the next Daemon release, in the
same tarball and package.

### Site

`.github/workflows/pages.yml` deploys when a non-prerelease that is the current
`releases/latest` is published, or on `gh workflow run pages.yml`. To publish a
site-only fix, run that dispatch. It deploys everything in `public/` on master.

## Debug a user's install

1. Run these commands on the affected machine:

   ```sh
   omatalk version
   omatalk status
   pacman -Q omatalk-bin
   systemctl --user status omatalk.service --no-pager -l
   journalctl --user -u omatalk.service -b --no-pager -n 80
   readlink /proc/$(systemctl --user show -p MainPID --value omatalk.service)/exe
   stat -c '%A %U:%G %n' "${XDG_RUNTIME_DIR:-/run/user/$UID}/omatalk/omatalk.sock" \
     ~/.config/omarchy/plugins/zerobearing.omatalk/manifest.json \
     ~/.config/omarchy/plugins/zerobearing.omatalk/BarWidget.qml
   ss -xap | grep -E 'omatalk|quickshell'
   ls ~/.local/bin/omatalk ~/.config/systemd/user/omatalk.service
   readlink ~/.config/omarchy/plugins/zerobearing.omatalk
   omarchy plugin list --json | grep -C 3 'zerobearing.omatalk'
   omarchy-shell shell listPlugins | grep -C 3 'zerobearing.omatalk'
   ```

   The `readlink` must print `/usr/bin/omatalk` with no `(deleted)`. A
   `(deleted)` means the Daemon still runs an old binary: run
   `systemctl --user restart omatalk.service`. The two `ls` paths are the
   curl-era install. If either exists, run the install one-liner to
   migrate. The plugin `readlink` must print
   `/usr/share/omatalk/omarchy-plugin/zerobearing.omatalk`. A plain directory
   there is the curl-era checkout: `omatalk setup` replaces it with the link.
   On the GitHub route `pacman -Qm` lists `omatalk-bin` and
   `pacman -Qi omatalk-bin` shows `Validated By : None`. Once OPR carries it,
   `-Qi` shows `Signature` and the package leaves `-Qm`.

2. Check each layer: the service and `omatalk status`, the socket and its
   Quickshell peer, whether the plugin is present and enabled, and QML errors in
   the logs. With no peer and a working status, try `omarchy restart shell`.
3. Ask before you change anything. Preserve `~/.config/omatalk/config.toml`,
   `~/.config/hypr/bindings.lua`, and the Omarchy shell layout.

Done when `omatalk status` works and a Quickshell peer is on the socket.

## Agent skills

### Prove a change

Prove a change on the real artifact with the `verify-omatalk` skill
(`.agents/skills/verify-omatalk/`), not a harness of your own. It drives the
CLI, the Daemon's lifecycle and memory saver, and the bar panel against an
isolated Daemon, and routes installs to `tools/vm/run`. Its `features/` map
names the drive and pass predicate for each feature. Follow its Shared host
rules: the user's service, shell, and config on this machine stay untouched.
A drive the map lacks belongs in the skill, in the same PR.

### Issue tracker

Issues live in GitHub Issues (`gh` CLI). See `docs/agents/issue-tracker.md`.

### Triage labels

Default five canonical triage role strings. See `docs/agents/triage-labels.md`.

### Domain docs

Single-context: `GLOSSARY.md` at root + `docs/adr/`. See `docs/agents/domain.md`.

### Bar plugin tests

`make test-plugin` runs `plugin/zerobearing.omatalk/tests/run.sh`: file checks,
`omarchy plugin validate`, and the QML tests. The QML tests need
`qmltestrunner` (`/usr/lib/qt6/bin/qmltestrunner`): they skip with a note when
it is missing, and CI sets `CI` so a missing runner fails there. Any `QWARN`
or `QCRITICAL` line fails the run, even when every test passes. The runner
prints only warnings raised inside a test function, so load the component under
test in `init()`. Run `make test-plugin` as well as `cargo test` for a plugin
change.

### Marketplace listing

The old marketplace listing of `zerobearing.omatalk` retires with the plugin
repo. The plugin must still show no install command. See
`docs/agents/plugin-marketplace.md`.

### Tests

`cargo test` is the whole suite. It covers unit and actor tests in `src/`, plus
black-box tests in `tests/` (`tests/installer/` is one binary split by topic).
The black-box tests drive the built binary and the shell scripts in temp dirs,
with the stubs in `tests/fakes/system` first on `PATH` and the fake engine
(`OMATALK_TEST_FAKE_ENGINE=1`). Shared helpers are in `tests/common/`.

`OMATALK_TEST_MINUTE_MS=<n>` makes the Daemon count one minute of
`unload_after_min` as `n` milliseconds (a positive integer; anything else is
ignored), at start and at each press. With `1000` and `unload_after_min = 1`
the model unloads 1 s after warm, so lifecycle checks, including the live
ones in `verify-omatalk`, take seconds. Unset, a minute is 60 s. It is a test
seam: do not document it in the README's Config table.

Tests that need the real onnxruntime, espeak-ng, or models are `#[ignore]`.
Run them with `cargo test --release -- --ignored`.

`tests/cli.rs` and `tests/site.rs` read `README.md`. They pin the Config table
and the install, uninstall, plugin, and render commands, so change those
together with the code or the site.

### Shell scripts

Writing or editing a bash or shell script: follow `docs/agents/code_style.md`.

### Lint & format

Run `make lint` before you open a PR:

```sh
make lint     # cargo fmt --check, cargo clippy --all-targets -D warnings
make format   # cargo fmt
```

The pre-commit hook needs a one-time `git config core.hooksPath .githooks`, so
a fresh clone does not have it. GitHub Actions runs `make lint` and the tests on
pushes to master and on pull requests. It never builds or publishes a release.
