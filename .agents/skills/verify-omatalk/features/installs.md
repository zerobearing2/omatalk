# Installs

The install one-liner, the by-hand commands, upgrades, reruns, refusals, and the curl-era migration put the `omatalk-bin` package on an Omarchy machine and leave a running Daemon, the plugin link, and the F8 line. They are proved in a throwaway Omarchy VM, never on this machine.

## Sub-features

- `install-fresh` installs on a machine with no omatalk.
- `install-by-hand` runs the four commands the site shows, then `omatalk setup`.
- `install-rerun` is a no-op the second time.
- `install-upgrade` moves an older package to the new version and restarts the Daemon on it.
- `install-downgrade-refused` refuses to replace a newer package.
- `install-bad-hash` stops before pacman when the package hash does not match.
- `install-curl-era` moves a curl-era install to the package.

## How to get to it (user POV)

- Run the one-liner from the site or README, or a release's `install.sh`.
- Run the by-hand commands from the site.

## Driving it with verify

Preconditions:

- The VM image is fetched: `tools/vm/fetch` puts it in `~/Claude/omatalk-vm/` (`OMATALK_VM_DIR` overrides).
- For a release or an RC, use its own assets: `GUEST_INSTALL_URL=https://github.com/zerobearing2/omatalk/releases/download/vX.Y.Z-rc.N/install.sh` and `GUEST_VERSION=X.Y.Zrc.N`.
- For an unreleased build, build the package and a stamped installer in a scratch folder `D`, then serve it. From the repo root, in bash: `source scripts/lib.sh && build_package "$PWD" target/release/omatalk X.Y.Z "$D" && mv "$PACKAGE_FILE" "$D/omatalk-bin-x86_64.pkg.tar.zst" && cp install.sh "$D/" && stamp_installer "$D/install.sh" X.Y.Z "$(sha256sum < "$D/omatalk-bin-x86_64.pkg.tar.zst" | cut -d' ' -f1)"`. Then run `tools/vm/serve "$D"`, and pass `GUEST_INSTALL_URL=http://10.0.2.2:8099/install.sh`, `OMATALK_DOWNLOAD_BASE=http://10.0.2.2:8099`, and `GUEST_VERSION=X.Y.Z`. The guest reaches the host at `10.0.2.2`.

Run `tools/vm/run <scenario>` with the variables its header lists. It prints a log directory with `run.log` and `result`. Pass: exit 0. Exit 3 is not a pass: only half the scenario ran. Exit 124 is the time limit (`OMATALK_VM_TIMEOUT`, default 900 s).

- **Smoke.** `tools/vm/run smoke`. No variables. Proves the guest boots clean.
- **Fresh.** `GUEST_INSTALL_URL=http://10.0.2.2:8099/install.sh GUEST_VERSION=<pkgver> OMATALK_DOWNLOAD_BASE=http://10.0.2.2:8099 tools/vm/run fresh`. Add `GUEST_REAL_TTY=1` to answer sudo's, pacman's, and setup's prompts on a pty as a person would.
- **By hand.** `GUEST_VERSION=<pkgver> GUEST_ASSET_BASE=<folder URL> tools/vm/run by-hand`. The default base is the latest release.
- **Rerun.** `GUEST_INSTALL_URL=… GUEST_VERSION=… tools/vm/run rerun`.
- **Upgrade.** Add `GUEST_PKG_OLDER_URL`, a package below `GUEST_VERSION`, to the fresh variables: `tools/vm/run upgrade`.
- **Downgrade refused.** `GUEST_INSTALL_URL=… GUEST_PKG_NEWER_URL=<newer package URL> tools/vm/run downgrade-refused`.
- **Bad hash.** `GUEST_INSTALL_URL=<install.sh with one digit of PKG_SHA256 changed> OMATALK_DOWNLOAD_BASE=… tools/vm/run bad-hash`.
- **Curl era.** `GUEST_INSTALL_URL=… GUEST_VERSION=… tools/vm/run curl-era`. `GUEST_CURL_ERA_URL` overrides the old installer (default v0.11.0's). Without `GUEST_INSTALL_URL` only half A runs and it exits 3.

## Gotchas

- Each scenario's header in `tools/vm/scenarios/` is the authority for its variables. Read it before a run.
- `tools/vm/run` forwards only `GUEST_*` and `OMATALK_DOWNLOAD_BASE` to the guest.
- `GUEST_VERSION` is the package's pkgver, so an RC is `0.12.3rc1`, not `0.12.3-rc.1`.
- Master's `install.sh` refuses to run until `stamp_installer` writes its version and package SHA-256.
- Never test an install on this machine. It runs `sudo pacman -U` and `omatalk setup`, which change the user's package, service, config, and F8 binding.
